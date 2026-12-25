//! `bridge/github/auth/install` of the shipped apps: Git on this computer uses the tokens that the
//! person gave the app.

use super::TerminalService;
use crate::{
    config::read_non_empty_env,
    error::BridgeError,
    legacy::protocol::{GitHubAuthGrantInput, GitHubAuthInstallRequest, GitHubAuthInstallResponse},
};
use reqwest::Client as HttpClient;
use serde_json::Value;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};
use tokio::fs;

pub(crate) const GITHUB_API_VERSION: &str = "2022-11-28";

pub(crate) const GITHUB_API_URL: &str = "https://api.github.com";

pub(crate) const GITHUB_HOST: &str = "github.com";

pub(crate) const GITHUB_CREDENTIALS_DIR_NAME: &str = ".clawdex";

pub(crate) const GITHUB_CREDENTIALS_FILE_NAME: &str = "github-credentials";

pub(crate) const GITHUB_GIT_CONFIG_FILE_NAME: &str = "github-git-auth.gitconfig";

#[derive(Debug, Clone)]
pub(crate) struct GitHubViewer {
    pub(crate) login: String,
    pub(crate) scopes: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct ResolvedGitHubAuthGrant {
    pub(crate) access_token: String,
    pub(crate) repositories: Vec<String>,
}

pub(crate) async fn install_github_git_auth(
    terminal: &TerminalService,
    folder: &Path,
    request: GitHubAuthInstallRequest,
) -> Result<GitHubAuthInstallResponse, BridgeError> {
    let resolved_grants = resolve_github_auth_grants(request)?;
    if resolved_grants.is_empty() {
        return Err(BridgeError::invalid_params(
            "At least one GitHub auth grant is required",
        ));
    }

    let mut login = None;
    let mut scopes = Vec::new();
    if let Some(first_grant) = resolved_grants.first() {
        if let Ok(viewer) = fetch_github_viewer(&first_grant.access_token).await {
            if !github_token_can_be_used_for_git_auth(&viewer.scopes) {
                return Err(BridgeError::forbidden(
                    "github_repo_scope_required",
                    "GitHub repository access is required. Sign in again from the app and approve the required repository access.",
                ));
            }
            login = Some(viewer.login);
            scopes = viewer.scopes;
        }
    }

    let credentials_file = resolve_github_credentials_file_path()?;
    let git_config_file = resolve_github_git_config_file_path()?;
    ensure_private_parent_dir(&credentials_file).await?;
    write_github_credentials_file(&credentials_file, &resolved_grants).await?;
    write_github_git_config_file(&git_config_file, &credentials_file, &resolved_grants).await?;
    configure_git_credential_store(terminal, folder, &credentials_file, &git_config_file).await?;

    Ok(GitHubAuthInstallResponse {
        installed: true,
        host: GITHUB_HOST.to_string(),
        login,
        scopes,
        credential_file: credentials_file.to_string_lossy().to_string(),
        grants_installed: resolved_grants.len(),
    })
}

pub(crate) fn resolve_github_auth_grants(
    request: GitHubAuthInstallRequest,
) -> Result<Vec<ResolvedGitHubAuthGrant>, BridgeError> {
    let raw_grants = if let Some(grants) = request.grants {
        grants
    } else if let Some(access_token) = request.access_token {
        vec![GitHubAuthGrantInput {
            access_token,
            repositories: request.repositories,
        }]
    } else {
        Vec::new()
    };

    let mut grants = Vec::new();
    for grant in raw_grants {
        let access_token = grant.access_token.trim().to_string();
        if access_token.is_empty() {
            continue;
        }

        let repositories =
            normalize_github_auth_repositories(grant.repositories.as_deref().unwrap_or(&[]));
        if repositories.is_empty() {
            continue;
        }

        grants.push(ResolvedGitHubAuthGrant {
            access_token,
            repositories,
        });
    }

    Ok(grants)
}

pub(crate) async fn fetch_github_viewer(access_token: &str) -> Result<GitHubViewer, BridgeError> {
    let trimmed = access_token.trim();
    if trimmed.is_empty() {
        return Err(BridgeError::invalid_params("accessToken must not be empty"));
    }

    let http = HttpClient::builder()
        .user_agent("clawdex-rust-bridge")
        .build()
        .map_err(|error| {
            BridgeError::server(&format!("failed to build GitHub auth client: {error}"))
        })?;
    let response = http
        .get(format!("{GITHUB_API_URL}/user"))
        .header("accept", "application/vnd.github+json")
        .header("x-github-api-version", GITHUB_API_VERSION)
        .bearer_auth(trimmed)
        .send()
        .await
        .map_err(|error| BridgeError::server(&format!("GitHub auth check failed: {error}")))?;

    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        let message = if let Ok(value) = serde_json::from_str::<Value>(&body) {
            value["message"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("GitHub auth check failed ({status})"))
        } else {
            format!("GitHub auth check failed ({status})")
        };
        return Err(BridgeError::server(&message));
    }

    let scopes = parse_github_oauth_scopes(
        response
            .headers()
            .get("x-oauth-scopes")
            .and_then(|value| value.to_str().ok()),
    );
    let payload = response.json::<Value>().await.map_err(|error| {
        BridgeError::server(&format!("failed to parse GitHub user response: {error}"))
    })?;
    let login = payload["login"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| BridgeError::server("GitHub auth check returned an invalid user payload"))?;

    Ok(GitHubViewer { login, scopes })
}

pub(crate) fn parse_github_oauth_scopes(header: Option<&str>) -> Vec<String> {
    header
        .unwrap_or_default()
        .split(',')
        .map(|value| value.trim().to_lowercase())
        .filter(|value| !value.is_empty())
        .collect()
}

pub(crate) fn github_scopes_allow_repo_access(scopes: &[String]) -> bool {
    scopes
        .iter()
        .any(|scope| scope == "repo" || scope == "public_repo")
}

pub(crate) fn github_token_can_be_used_for_git_auth(scopes: &[String]) -> bool {
    scopes.is_empty() || github_scopes_allow_repo_access(scopes)
}

pub(crate) fn normalize_github_auth_repositories(repositories: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut normalized = Vec::new();

    for repository in repositories {
        let trimmed = repository.trim().trim_matches('/');
        let Some((owner, name)) = trimmed.split_once('/') else {
            continue;
        };
        if owner.is_empty() || name.is_empty() || name.contains('/') {
            continue;
        }

        let key = format!(
            "{}/{}",
            owner.to_ascii_lowercase(),
            name.to_ascii_lowercase()
        );
        if seen.insert(key) {
            normalized.push(format!("{owner}/{name}"));
        }
    }

    normalized.sort_unstable_by_key(|repository| repository.to_ascii_lowercase());
    normalized
}

pub(crate) fn resolve_github_credentials_dir_path() -> Result<PathBuf, BridgeError> {
    let home = read_non_empty_env("HOME")
        .ok_or_else(|| BridgeError::server("HOME is not set; cannot install GitHub auth"))?;
    Ok(PathBuf::from(home).join(GITHUB_CREDENTIALS_DIR_NAME))
}

pub(crate) fn resolve_github_credentials_file_path() -> Result<PathBuf, BridgeError> {
    Ok(resolve_github_credentials_dir_path()?.join(GITHUB_CREDENTIALS_FILE_NAME))
}

pub(crate) fn resolve_github_git_config_file_path() -> Result<PathBuf, BridgeError> {
    Ok(resolve_github_credentials_dir_path()?.join(GITHUB_GIT_CONFIG_FILE_NAME))
}

pub(crate) async fn ensure_private_parent_dir(path: &Path) -> Result<(), BridgeError> {
    let Some(parent) = path.parent() else {
        return Err(BridgeError::server(
            "failed to resolve GitHub credential directory",
        ));
    };
    fs::create_dir_all(parent).await.map_err(|error| {
        BridgeError::server(&format!("failed to create GitHub auth directory: {error}"))
    })?;
    #[cfg(unix)]
    {
        fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
            .await
            .map_err(|error| {
                BridgeError::server(&format!(
                    "failed to secure GitHub auth directory permissions: {error}"
                ))
            })?;
    }
    Ok(())
}

pub(crate) async fn write_github_credentials_file(
    credentials_file: &Path,
    grants: &[ResolvedGitHubAuthGrant],
) -> Result<(), BridgeError> {
    let mut content = String::new();
    for grant in grants {
        for repository in &grant.repositories {
            content.push_str(&format!(
                "https://x-access-token:{}@{GITHUB_HOST}/{repository}\n",
                grant.access_token
            ));
            content.push_str(&format!(
                "https://x-access-token:{}@{GITHUB_HOST}/{repository}.git\n",
                grant.access_token
            ));
        }
    }

    fs::write(credentials_file, content)
        .await
        .map_err(|error| {
            BridgeError::server(&format!("failed to write GitHub credentials: {error}"))
        })?;
    #[cfg(unix)]
    {
        fs::set_permissions(credentials_file, std::fs::Permissions::from_mode(0o600))
            .await
            .map_err(|error| {
                BridgeError::server(&format!(
                    "failed to secure GitHub credential permissions: {error}"
                ))
            })?;
    }
    Ok(())
}

pub(crate) async fn write_github_git_config_file(
    git_config_file: &Path,
    credentials_file: &Path,
    grants: &[ResolvedGitHubAuthGrant],
) -> Result<(), BridgeError> {
    let helper_value = format!("store --file {}", credentials_file.to_string_lossy());
    let mut content = String::from(
        "[credential \"https://github.com\"]\n\tuseHttpPath = true\n[url \"https://github.com/\"]\n\tinsteadOf = git@github.com:\n\tinsteadOf = ssh://git@github.com/\n",
    );

    for grant in grants {
        for repository in &grant.repositories {
            for context in [
                format!("https://{GITHUB_HOST}/{repository}"),
                format!("https://{GITHUB_HOST}/{repository}.git"),
            ] {
                content.push_str(&format!(
                    "[credential \"{context}\"]\n\thelper =\n\thelper = {helper_value}\n\tusername = x-access-token\n"
                ));
            }
        }
    }

    fs::write(git_config_file, content).await.map_err(|error| {
        BridgeError::server(&format!("failed to write GitHub git config: {error}"))
    })?;
    #[cfg(unix)]
    {
        fs::set_permissions(git_config_file, std::fs::Permissions::from_mode(0o600))
            .await
            .map_err(|error| {
                BridgeError::server(&format!(
                    "failed to secure GitHub git config permissions: {error}"
                ))
            })?;
    }
    Ok(())
}

pub(crate) async fn configure_git_credential_store(
    terminal: &TerminalService,
    folder: &Path,
    credentials_file: &Path,
    git_config_file: &Path,
) -> Result<(), BridgeError> {
    let helper_value = format!("store --file {}", credentials_file.to_string_lossy());
    let include_path = git_config_file.to_string_lossy().to_string();
    let commands = vec![
        (
            vec![
                "config".to_string(),
                "--global".to_string(),
                "--fixed-value".to_string(),
                "--unset-all".to_string(),
                "credential.helper".to_string(),
                helper_value.clone(),
            ],
            true,
        ),
        (
            vec![
                "config".to_string(),
                "--global".to_string(),
                "--fixed-value".to_string(),
                "--unset-all".to_string(),
                "credential.https://github.com.helper".to_string(),
                helper_value.clone(),
            ],
            true,
        ),
        (
            vec![
                "config".to_string(),
                "--global".to_string(),
                "--fixed-value".to_string(),
                "--unset-all".to_string(),
                "credential.https://github.com.username".to_string(),
                "x-access-token".to_string(),
            ],
            true,
        ),
        (
            vec![
                "config".to_string(),
                "--global".to_string(),
                "--fixed-value".to_string(),
                "--unset-all".to_string(),
                "include.path".to_string(),
                include_path.clone(),
            ],
            true,
        ),
        (
            vec![
                "config".to_string(),
                "--global".to_string(),
                "--add".to_string(),
                "include.path".to_string(),
                include_path,
            ],
            false,
        ),
    ];

    for (args, allow_missing) in commands {
        let result = terminal
            .execute_binary("git", &args, folder.to_path_buf(), None)
            .await?;

        let code = result.code.unwrap_or(-1);
        if code != 0 && !(allow_missing && code == 5) {
            return Err(BridgeError::server(
                &(if !result.stderr.is_empty() {
                    result.stderr
                } else if !result.stdout.is_empty() {
                    result.stdout
                } else {
                    "failed to configure git credentials".to_string()
                }),
            ));
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_oauth_scope_header_parsing_is_trimmed_and_lowercased() {
        let scopes = parse_github_oauth_scopes(Some("workflow, repo, Read:User , public_repo"));
        assert_eq!(
            scopes,
            vec![
                "workflow".to_string(),
                "repo".to_string(),
                "read:user".to_string(),
                "public_repo".to_string()
            ]
        );
    }

    #[test]
    fn github_repo_scope_check_accepts_repo_and_public_repo() {
        assert!(github_scopes_allow_repo_access(&["repo".to_string()]));
        assert!(github_scopes_allow_repo_access(
            &["public_repo".to_string()]
        ));
        assert!(!github_scopes_allow_repo_access(&[
            "workflow".to_string(),
            "read:user".to_string()
        ]));
    }

    #[test]
    fn github_git_auth_accepts_github_app_user_tokens_without_scope_headers() {
        assert!(github_token_can_be_used_for_git_auth(&[]));
        assert!(github_token_can_be_used_for_git_auth(&["repo".to_string()]));
        assert!(!github_token_can_be_used_for_git_auth(&[
            "workflow".to_string(),
            "read:user".to_string()
        ]));
    }
}
