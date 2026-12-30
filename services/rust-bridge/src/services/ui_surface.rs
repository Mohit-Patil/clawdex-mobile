//! Cards that a program shows in the shipped apps (docs/legacy-contract.md).

use crate::error::BridgeError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeUiSurface {
    pub(crate) id: String,
    pub(crate) thread_id: String,
    pub(crate) turn_id: Option<String>,
    pub(crate) kind: Option<String>,
    pub(crate) presentation: BridgeUiPresentation,
    pub(crate) tone: Option<BridgeUiTone>,
    pub(crate) title: String,
    pub(crate) subtitle: Option<String>,
    pub(crate) body_markdown: Option<String>,
    #[serde(default)]
    pub(crate) blocks: Vec<BridgeUiBlock>,
    #[serde(default)]
    pub(crate) actions: Vec<BridgeUiAction>,
    pub(crate) dismissible: Option<bool>,
    pub(crate) created_at: Option<String>,
    pub(crate) updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum BridgeUiPresentation {
    WorkflowCard,
    Modal,
    Banner,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum BridgeUiTone {
    Neutral,
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum BridgeUiBlock {
    Text {
        text: String,
    },
    Markdown {
        markdown: String,
    },
    Checklist {
        items: Vec<BridgeUiChecklistItem>,
    },
    KeyValue {
        items: Vec<BridgeUiKeyValueItem>,
    },
    Code {
        text: String,
        language: Option<String>,
    },
    Progress {
        label: String,
        value: f64,
        max: f64,
        detail: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeUiChecklistItem {
    pub(crate) label: String,
    pub(crate) status: Option<BridgeUiChecklistStatus>,
    pub(crate) detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum BridgeUiChecklistStatus {
    Pending,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeUiKeyValueItem {
    pub(crate) label: String,
    pub(crate) value: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeUiAction {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) style: Option<BridgeUiActionStyle>,
    pub(crate) dismisses_surface: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum BridgeUiActionStyle {
    Primary,
    Secondary,
    Destructive,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResolveBridgeUiSurfaceRequest {
    pub(crate) id: String,
    pub(crate) thread_id: String,
    pub(crate) turn_id: Option<String>,
    pub(crate) action_id: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DismissBridgeUiSurfaceRequest {
    pub(crate) id: String,
    pub(crate) thread_id: Option<String>,
}

pub(crate) fn validate_bridge_ui_surface(surface: &BridgeUiSurface) -> Result<(), BridgeError> {
    if surface.id.trim().is_empty() {
        return Err(BridgeError::invalid_params("id must not be empty"));
    }
    if surface.thread_id.trim().is_empty() {
        return Err(BridgeError::invalid_params("threadId must not be empty"));
    }
    if surface.title.trim().is_empty() {
        return Err(BridgeError::invalid_params("title must not be empty"));
    }

    for block in &surface.blocks {
        validate_bridge_ui_block(block)?;
    }
    for action in &surface.actions {
        if action.id.trim().is_empty() {
            return Err(BridgeError::invalid_params("action id must not be empty"));
        }
        if action.label.trim().is_empty() {
            return Err(BridgeError::invalid_params(
                "action label must not be empty",
            ));
        }
    }

    Ok(())
}

pub(crate) fn validate_bridge_ui_block(block: &BridgeUiBlock) -> Result<(), BridgeError> {
    match block {
        BridgeUiBlock::Text { text } if text.trim().is_empty() => {
            Err(BridgeError::invalid_params("text block must not be empty"))
        }
        BridgeUiBlock::Markdown { markdown } if markdown.trim().is_empty() => Err(
            BridgeError::invalid_params("markdown block must not be empty"),
        ),
        BridgeUiBlock::Checklist { items } if items.is_empty() => Err(BridgeError::invalid_params(
            "checklist block must contain at least one item",
        )),
        BridgeUiBlock::Checklist { items } => {
            if items.iter().any(|item| item.label.trim().is_empty()) {
                return Err(BridgeError::invalid_params(
                    "checklist item label must not be empty",
                ));
            }
            Ok(())
        }
        BridgeUiBlock::KeyValue { items } if items.is_empty() => Err(BridgeError::invalid_params(
            "keyValue block must contain at least one item",
        )),
        BridgeUiBlock::KeyValue { items } => {
            if items
                .iter()
                .any(|item| item.label.trim().is_empty() || item.value.trim().is_empty())
            {
                return Err(BridgeError::invalid_params(
                    "keyValue item label and value must not be empty",
                ));
            }
            Ok(())
        }
        BridgeUiBlock::Code { text, .. } if text.trim().is_empty() => {
            Err(BridgeError::invalid_params("code block must not be empty"))
        }
        BridgeUiBlock::Progress {
            label, value, max, ..
        } => {
            if label.trim().is_empty() {
                return Err(BridgeError::invalid_params(
                    "progress label must not be empty",
                ));
            }
            if !value.is_finite() || !max.is_finite() || *max <= 0.0 || *value < 0.0 {
                return Err(BridgeError::invalid_params(
                    "progress value must be finite and max must be greater than zero",
                ));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}
