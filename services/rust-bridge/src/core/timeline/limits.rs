//! How much an object shows of the texts and lists that agents and people make as long as they
//! like. With these limits an item fits into a frame together with its turn, and so does a session
//! without items: that is what the answers of a timeline need.

use super::{cut, json_len, INLINE_TEXT_BYTES, INPUT_BYTES};
use crate::core::model::{
    AnswerValue, Item, ItemBody, OptionDesc, OptionValue, Request, SessionDetail, ShownBlock,
};
use serde::Serialize;

/// A title: more than any screen has room for.
const LINE_BYTES: usize = 1_024;
/// A text block of a message. `Item.text` has the text of a message that was sent.
const BLOCK_TEXT_BYTES: usize = 4_096;
/// Each list of an item, a turn or a request.
pub const LIST_BYTES: usize = 32_768;
/// All options of a session: enough for 900 models.
const OPTIONS_BYTES: usize = 98_304;
const COMMANDS_BYTES: usize = 49_152;
/// What a command says about itself. Some agents put a manual there.
const COMMAND_TEXT_BYTES: usize = 256;
/// The text blocks of all messages that wait.
const QUEUE_BYTES: usize = 32_768;
/// All open requests of a session: at least one, however long it is.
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

fn request(request: &mut Request) {
    shorten(&mut request.title, LINE_BYTES);
    shorten_if(&mut request.detail.command, INPUT_BYTES);
    if let Some(paths) = &mut request.detail.paths {
        fit(paths, LIST_BYTES);
    }
    if let Some(options) = &mut request.options {
        fit(options, LIST_BYTES);
    }
    if let Some(fields) = &mut request.fields {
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
    options(&mut session.options);
    for command in &mut session.commands {
        shorten(&mut command.description, COMMAND_TEXT_BYTES);
    }
    fit(&mut session.commands, COMMANDS_BYTES);
    // Every message that waits is shown. The more there are, the less each one shows.
    let waiting = &mut session.queue.items;
    let share = QUEUE_BYTES / waiting.len().max(1);
    for message in waiting {
        texts(&mut message.content, share.min(BLOCK_TEXT_BYTES));
    }
}

/// Some agents offer more models than fit. The one that is set moves to the front and stays.
fn options(options: &mut [OptionDesc]) {
    let too_much = json_len(&options).saturating_sub(OPTIONS_BYTES);
    let count = |option: &OptionDesc| option.choices.as_ref().map_or(0, Vec::len);
    let Some(longest) = options.iter_mut().max_by_key(|option| count(option)) else {
        return;
    };
    let Some(choices) = longest.choices.as_mut().filter(|_| too_much > 0) else {
        return;
    };
    let is_set = |value: &str| longest.value == OptionValue::Choice(value.to_string());
    if let Some(at) = choices.iter().position(|choice| is_set(&choice.value)) {
        choices[..=at].rotate_right(1);
    }
    fit(choices, json_len(choices).saturating_sub(too_much));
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
