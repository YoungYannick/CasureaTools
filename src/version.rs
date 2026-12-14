// 发布工具和资源脚本共用严格的四段日期版本校验
pub fn parse_release(tag: &str) -> Result<(&str, [u16; 4]), &'static str> {
    let value = tag.strip_prefix(['v', 'V']).unwrap_or(tag);
    let mut parts = value.split('.');
    let mut digits = [0; 4];
    for n in &mut digits {
        let s = parts.next().ok_or("缺少版本段")?;
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err("版本应为四段十进制数字");
        }
        *n = s.parse().map_err(|_| "版本分段为空或超出 0–65535")?;
    }
    if parts.next().is_some() {
        return Err("多余的版本段");
    }
    let [year, month, day, _] = digits;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return Err("月份无效"),
    };
    if year == 0 || !(1..=days).contains(&day) {
        return Err("日期无效");
    }
    Ok((value, digits))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_dates() {
        assert_eq!(
            parse_release("V2024.02.29.65535").unwrap().0,
            "2024.02.29.65535"
        );
        for tag in [
            "dev-latest",
            "v2026.2.29.0",
            "2100.2.29.1",
            "2025.1.2.65536",
            "v2026.1.1.1.2",
            "2025.12.0.2",
            "2025.1.1.+1",
        ] {
            assert!(parse_release(tag).is_err(), "{tag}");
        }
    }
}
