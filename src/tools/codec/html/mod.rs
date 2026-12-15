pub fn process(input: &str, reverse: bool) -> String {
    if reverse {
        html_escape::decode_html_entities(input).into_owned()
    } else {
        html_escape::encode_quoted_attribute(input).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_and_invalid_entities_survive() {
        let source = "<中文 a='\"&'>\n";
        let encoded = process(source, false);
        assert!(!encoded.contains(['<', '>', '\'', '"']));
        assert_eq!(process(&encoded, true), source);
        assert_eq!(
            process("&bad;&lt;&#xD800;&#0;&#65;&#x4E2D;", true),
            "&bad;<&#xD800;&#0;A中"
        );
    }
}
