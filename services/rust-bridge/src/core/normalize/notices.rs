//! What the bridge itself tells the person about a turn (the table at the end of section 7.12).

use super::{facts::PROVIDER_ERROR, Ctx, Normalizer, Step};
use crate::core::{
    model::{ErrorCode, ItemBody, NoticeLevel, TurnError},
    timeline::Timeline,
};

/// What happened to the turn.
#[derive(Debug, Clone, Copy)]
pub enum TurnNotice<'a> {
    /// The turn runs in another mode than the person chose. Both are the values of the option.
    ModeNotApplied { chosen: &'a str, current: &'a str },
    /// It failed: T3, T13 and T14.
    Failed(&'a TurnError),
    /// The agent did not confirm that it stopped (T16).
    StopForced,
}

/// Adds the notice to the active turn.
pub fn turn_notice(timeline: &mut Timeline, ctx: &Ctx, notice: TurnNotice) {
    let name = ctx.agent_name;
    let mut memory = Normalizer::default();
    let mut step = Step::new(&mut memory, timeline, ctx);
    match notice {
        TurnNotice::ModeNotApplied { chosen, current } => {
            let text = format!(
                "{name} did not accept mode \"{chosen}\". This turn runs in mode \"{current}\"."
            );
            let level = NoticeLevel::Warning;
            step.notice("Mode not applied", &text, level, "mode_not_applied");
        }
        TurnNotice::Failed(error) => {
            let code = word(error.code);
            // Some agents give the reason themselves, just before the turn fails.
            if let Some(mut item) = step.last_notice(PROVIDER_ERROR).cloned() {
                if let ItemBody::Notice { notice } = &mut item.body {
                    notice.code = code;
                }
                step.put(item);
                return;
            }
            let title = match error.code {
                ErrorCode::AgentCrashed => format!("{name} stopped"),
                _ => "Turn failed".to_string(),
            };
            step.notice(&title, &error.message, NoticeLevel::Error, &code);
        }
        TurnNotice::StopForced => {
            let text = format!("{name} did not confirm the stop. The bridge ended the turn.");
            step.notice("Stop forced", &text, NoticeLevel::Warning, "stop_forced");
        }
    }
}

/// The word of the protocol. A ledger can hold one of a newer version.
fn word(code: ErrorCode) -> String {
    let word = serde_json::to_value(code).unwrap_or_default();
    word.as_str().unwrap_or("agent_error").to_string()
}
