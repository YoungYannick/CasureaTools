mod ansi;
mod html;
pub(crate) mod parser;
pub(crate) mod table;

pub(crate) use ansi::AnsiSpan;

pub(crate) fn local_anchor(target: &str) -> Option<String> {
    percent_encoding::percent_decode_str(target.strip_prefix('#')?)
        .decode_utf8()
        .ok()
        .map(|value| value.into_owned())
}

pub(crate) fn index_ansi_lines(starts: &mut Vec<i32>, first: i32, spans: &[AnsiSpan]) {
    starts.push(first);
    for (index, span) in spans.iter().enumerate() {
        if span.text.contains('\n') {
            starts.push(first + index as i32);
        }
    }
    starts.push(first + spans.len() as i32);
}
