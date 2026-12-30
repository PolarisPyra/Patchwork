use std::collections::HashMap;

const MAX_CHOICES: usize = 9;
const RECEIPT_MS: u64 = 2_400;
const SHEET_RADIUS: f32 = 16.;
const ROW_RADIUS: f32 = 8.;
const OWN_LABEL: &str = "Write your own response…";

pub struct Answering {
    id: String,
    answers: HashMap<String, Vec<String>>,
    in_composer: bool,
    submitting: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AnsweredReceipt {
    chat_id: Option<String>,
    seq: u64,
    summary: String,
}

pub struct ChoiceForm {
    key: String,
    cursor: Option<usize>,
    selected: Vec<usize>,
    receipt: Option<AnsweredReceipt>,
}

struct Prompt {
    key: String,
    question: Option<String>,
    header: Option<String>,
    options: Vec<String>,
    descriptions: Vec<String>,
    multi_select: bool,
    step: Option<(usize, usize)>,
}

mod parse;
mod rows;
mod state;
mod view;

pub use view::panel;
