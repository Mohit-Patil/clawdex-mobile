//! OpenCode 1 lists over ACP only the project that it was started in. The web server that it runs
//! beside ACP lists all of them. Nothing else goes that way.

use crate::acp::{
    process::Launch,
    profile::{AgentProfile, WebList},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use chrono::DateTime;
use reqwest::Client;
use serde_json::{json, Value};
use std::{net::TcpListener, time::Duration};

const LIMIT: Duration = Duration::from_secs(10);

pub struct Web {
    rule: WebList,
    port: u16,
    password: String,
}

impl Web {
    /// Tells the agent where to listen, if it needs this way. The password goes only into its
    /// environment, where nobody else on the computer can read it.
    pub fn prepare(
        profile: &AgentProfile,
        version: Option<&str>,
        launch: &mut Launch,
    ) -> Option<Self> {
        let rule = profile.web_list?;
        let major: u64 = version?.split('.').next()?.parse().ok()?;
        if major >= rule.before {
            return None;
        }
        // Free now, and hardly taken in the moment until the agent takes it.
        let port = TcpListener::bind("127.0.0.1:0").and_then(|free| free.local_addr());
        let port = port.ok()?.port();
        let mut random = [0; 32];
        getrandom::fill(&mut random).ok()?;
        let password = URL_SAFE_NO_PAD.encode(random);
        let args = ["--hostname", "127.0.0.1", "--port", &port.to_string()];
        launch.args.extend(args.map(str::to_string));
        launch
            .env
            .push((rule.password_env.to_string(), password.clone()));
        Some(Self {
            rule,
            port,
            password,
        })
    }

    /// The sessions as `session/list` would have them.
    pub async fn sessions(&self) -> Result<Vec<Value>, String> {
        // A proxy of the person has no way to this computer.
        let client = Client::builder().no_proxy().timeout(LIMIT).build();
        let url = format!("http://127.0.0.1:{}{}", self.port, self.rule.path);
        let sessions = async {
            let request = client?.get(url);
            let request = request.basic_auth(self.rule.user, Some(&self.password));
            let answer = request.send().await?.error_for_status()?;
            answer.json::<Vec<Value>>().await
        };
        let sessions = sessions.await.map_err(|error| error.to_string())?;
        Ok(sessions.iter().map(row).collect())
    }
}

fn row(session: &Value) -> Value {
    let updated = session["time"]["updated"].as_i64();
    let updated = updated.and_then(DateTime::from_timestamp_millis);
    json!({
        "sessionId": session["id"],
        "cwd": session["directory"],
        "title": session["title"],
        "updatedAt": updated.map(|time| time.to_rfc3339()),
    })
}
