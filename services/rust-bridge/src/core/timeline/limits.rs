//! How much an object shows of the texts and lists that agents and people make as long as they
//! like. The limits add up to less than a frame: those of an item with its turn, and those of a
//! session with its open requests. That is what the answers of a timeline need.

use super::{json_len, INLINE_TEXT_BYTES, INPUT_BYTES};
use crate::core::model::{
    AnswerValue, Choice, Item, ItemBody, OptionDesc, OptionValue, Request, SessionDetail,
    ShownBlock, Turn,
};
use crate::cut;
use serde::Serialize;

/// A title: more than any screen has room for.
const LINE_BYTES: usize = 1_024;
/// A text block of a message, or an error. `Item.text` has the text of a message that was sent.
pub const BLOCK_TEXT_BYTES: usize = 4_096;
/// Each list of an item or a turn.
pub const LIST_BYTES: usize = 32_768;
/// What a call made: about 50 pictures. Some calls write a whole folder of them.
const MADE_BYTES: usize = 8_192;
/// All options of a session: enough for 700 models.
const OPTIONS_BYTES: usize = 81_920;
const COMMANDS_BYTES: usize = 40_960;
/// What a command says about itself. Some agents put a manual there.
const COMMAND_TEXT_BYTES: usize = 256;
/// The messages that wait.
const QUEUE_BYTES: usize = 49_152;
/// All open requests of a session. Alone, none of them is as long.
const REQUESTS_BYTES: usize = 65_536;

/// What a row shows as the title of a session: one line. Some agents give the whole first message.
pub fn title(text: &str) -> String {
    let mut title = one_line(cut::raw_start(text, 4 * LINE_BYTES));
    shorten(&mut title, LINE_BYTES);
    title
}

/// Without line breaks and other white space that a line has no room for.
pub fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn item(item: &mut Item) {
    shorten(&mut item.title, LINE_BYTES);
    match &mut item.body {
        ItemBody::User { user } => {
            texts(&mut user.content, BLOCK_TEXT_BYTES);
            fit(&mut user.content, LIST_BYTES);
        }
        ItemBody::Tool { tool } => {
            shorten_if(&mut tool.command, INPUT_BYTES);
            fit(&mut tool.locations, LIST_BYTES);
            for made in &mut tool.made {
                shorten(&mut made.name, LINE_BYTES);
            }
            fit(&mut tool.made, MADE_BYTES);
            if let Some(review) = &mut tool.review {
                shorten_if(&mut review.rationale, BLOCK_TEXT_BYTES);
            }
        }
        ItemBody::Plan { plan } => {
            shorten_if(&mut plan.markdown, INLINE_TEXT_BYTES);
            if let Some(entries) = &mut plan.entries {
                fit(entries, LIST_BYTES);
            }
        }
        ItemBody::Request { request: about } => request(about),
        ItemBody::Assistant | ItemBody::Thought | ItemBody::Notice { .. } | ItemBody::Unlisted => {}
    }
}

pub fn turn(turn: &mut Turn) {
    if let Some(error) = &mut turn.error {
        shorten(&mut error.message, BLOCK_TEXT_BYTES);
    }
}

/// The texts get shorter before a list does: without its last option nobody could say no.
fn request(request: &mut Request) {
    shorten(&mut request.title, LINE_BYTES);
    shorten_if(&mut request.detail.command, INPUT_BYTES);
    if let Some(paths) = &mut request.detail.paths {
        fit(paths, INPUT_BYTES);
    }
    if let Some(options) = &mut request.options {
        for option in options.iter_mut() {
            shorten(&mut option.name, LINE_BYTES);
        }
        fit(options, INPUT_BYTES);
    }
    if let Some(fields) = &mut request.fields {
        for field in fields.iter_mut() {
            shorten(&mut field.label, LINE_BYTES);
            shorten_if(&mut field.description, BLOCK_TEXT_BYTES);
            for option in field.options.iter_mut().flatten() {
                shorten(&mut option.label, LINE_BYTES);
                shorten_if(&mut option.description, LINE_BYTES);
            }
        }
        fit(fields, LIST_BYTES);
    }
    let answers = request.resolution.as_mut();
    if let Some(answers) = answers.and_then(|resolution| resolution.answers.as_mut()) {
        let share = LIST_BYTES / answers.len().max(1);
        for answer in answers.values_mut() {
            match answer {
                AnswerValue::Text(text) => shorten(text, share),
                AnswerValue::Multi(values) => fit(values, share),
                AnswerValue::Boolean(_) | AnswerValue::Number(_) => {}
            }
        }
    }
}

/// The oldest ones stay.
pub fn requests(requests: &mut Vec<Request>) {
    fit(requests, REQUESTS_BYTES);
}

pub fn session(session: &mut SessionDetail) {
    shorten(&mut session.row.title, LINE_BYTES);
    shorten_if(&mut session.history.message, LINE_BYTES);
    options(&mut session.options);
    for command in &mut session.commands {
        shorten(&mut command.description, COMMAND_TEXT_BYTES);
    }
    fit(&mut session.commands, COMMANDS_BYTES);
    // The more texts wait, the less of each is shown.
    let waiting = &mut session.queue.items;
    let blocks: usize = waiting.iter().map(|message| message.content.len()).sum();
    let share = QUEUE_BYTES / 2 / blocks.max(1);
    for message in waiting.iter_mut() {
        texts(&mut message.content, share.min(BLOCK_TEXT_BYTES));
    }
    fit(waiting, QUEUE_BYTES);
}

/// Some agents offer more models than fit. The longest list gets shorter until all fit. The choice
/// that is set moves to its front and stays.
fn options(options: &mut Vec<OptionDesc>) {
    while json_len(options) > OPTIONS_BYTES {
        let options = options.iter_mut();
        let lists = options.filter_map(|option| Some((&option.value, option.choices.as_mut()?)));
        let longest = lists.max_by_key(|(_, choices)| choices.len());
        let Some((set, choices)) = longest.filter(|(_, choices)| choices.len() > 1) else {
            break;
        };
        let is_set = |choice: &Choice| *set == OptionValue::Choice(choice.value.clone());
        if let Some(at) = choices.iter().position(is_set) {
            choices[..=at].rotate_right(1);
        }
        choices.truncate(choices.len() * 7 / 8);
    }
    fit(options, OPTIONS_BYTES);
}

fn texts(content: &mut [ShownBlock], max: usize) {
    for block in content {
        if let ShownBlock::Text { text, truncated } = block {
            let start = cut::start(text, max).len();
            if start < text.len() {
                text.truncate(start);
                *truncated = Some(true);
            }
        }
    }
}

/// Cuts a text and marks the place.
fn shorten(text: &mut String, max: usize) {
    const MARK: &str = "\u{2026}";
    if cut::start(text, max).len() < text.len() {
        text.truncate(cut::start(text, max.saturating_sub(MARK.len())).len());
        text.push_str(MARK);
    }
}

fn shorten_if(text: &mut Option<String>, max: usize) {
    if let Some(text) = text {
        shorten(text, max);
    }
}

/// Keeps the first entries, as many as fit.
pub fn fit<T: Serialize>(list: &mut Vec<T>, max: usize) {
    let mut size = 0;
    let too_many = list.iter().position(|entry| {
        size += json_len(entry) + 1;
        size > max
    });
    if let Some(at) = too_many {
        list.truncate(at);
    }
}
