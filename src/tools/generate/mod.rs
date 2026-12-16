pub mod hash;
pub mod lorem;
pub mod password;
pub mod ssh_key;
pub mod uuid;

use crate::tools::Issue;
use slint::{Model, ModelRc, SharedString};

const MAX_COUNT: usize = 10_000;

fn quantity(text: &str) -> Result<usize, Issue> {
    text.trim()
        .parse::<usize>()
        .ok()
        .filter(|n| (1..=MAX_COUNT).contains(n))
        .ok_or_else(|| Issue::new("generator.bad_count").with("max", MAX_COUNT))
}

fn join_rows(rows: ModelRc<SharedString>) -> SharedString {
    let mut output = String::new();
    for (index, value) in rows.iter().enumerate() {
        if index > 0 {
            output.push('\n');
        }
        output.push_str(&value);
    }
    output.into()
}
