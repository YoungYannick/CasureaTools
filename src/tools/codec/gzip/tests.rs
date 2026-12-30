use super::*;

fn compress(input: &str, encoding: i32, level: i32) -> Output {
    process(input, false, encoding, level, || Ok(())).unwrap()
}

fn decompress(input: &str, encoding: i32) -> Result<Output, Issue> {
    process(input, true, encoding, 6, || Ok(()))
}

#[test]
fn deterministic_round_trips_cover_empty_encodings_and_level_edges() {
    for encoding in 0..4 {
        for text in [
            "",
            "中文 + abc\r\n\t",
            if encoding == 3 {
                "\u{feff}正文"
            } else {
                "abc"
            },
        ] {
            for level in [1, 6, 9] {
                let result = compress(text, encoding, level);
                assert_eq!(result.text, compress(text, encoding, level).text);
                assert!(!result.text.contains(['\r', '\n']));
                assert_eq!(result.base64_chars % 4, 0);
                assert_eq!(decompress(&result.text, encoding).unwrap().text, text);
                assert_eq!(
                    result.plain_bytes,
                    encode_text(text, encoding).unwrap().len()
                );
                let bytes = STANDARD.decode(&result.text).unwrap();
                assert_eq!(&bytes[4..8], &[0, 0, 0, 0]);
                assert_eq!(bytes[3], 0);
            }
        }
    }
    assert_eq!(
        decompress(&compress("中🦀", 2, 6).text, 2).unwrap().text,
        "中🦀"
    );
    assert!(process("🦀", false, 1, 6, || Ok(())).is_err());
    for level in [0, 10] {
        assert!(process("a", false, 0, level, || Ok(())).is_err());
    }
}

#[test]
fn strict_base64_and_gzip_integrity() {
    for bad in [
        "", "AA=A", "Zg=", "Zg===", "Zh==", "Zg", "AA__", "Z g==", "A", "中文",
    ] {
        assert!(decompress(bad, 0).is_err(), "{bad}");
    }
    let valid = STANDARD.decode(compress("valid", 0, 6).text).unwrap();
    for length in 0..valid.len() {
        assert!(
            decompress(&STANDARD.encode(&valid[..length]), 0).is_err(),
            "{length}"
        );
    }
    let mut corrupt = valid.clone();
    let crc = corrupt.len() - 8;
    corrupt[crc] ^= 1;
    assert!(decompress(&STANDARD.encode(corrupt), 0).is_err());
    for tail in [b"garbage".as_slice(), &[0], &[0x1f, 0x8b]] {
        let mut bytes = valid.clone();
        bytes.extend_from_slice(tail);
        assert!(decompress(&STANDARD.encode(bytes), 0).is_err());
    }
}

#[test]
fn concatenated_members_and_strict_character_decoding() {
    let mut bytes = STANDARD.decode(compress("first中", 0, 6).text).unwrap();
    bytes.extend(STANDARD.decode(compress("second🦀", 0, 6).text).unwrap());
    assert_eq!(
        decompress(&STANDARD.encode(bytes), 0).unwrap().text,
        "first中second🦀"
    );
    assert!(decompress(&compress("🦀", 2, 6).text, 1).is_err());
    let mut encoder = GzBuilder::new().write(Vec::new(), Compression::default());
    encoder.write_all(&[0xff]).unwrap();
    let bad = STANDARD.encode(encoder.finish().unwrap());
    assert!(decompress(&bad, 0).is_err());
    assert!(decompress(&bad, 3).is_err());
}

#[test]
fn limits_apply_before_or_during_expansion_and_cancellation_is_checked() {
    let boundary = "a".repeat(TEXT_LIMIT);
    for encoding in [0, 3] {
        let encoded = compress(&boundary, encoding, 6);
        assert_eq!(
            decompress(&encoded.text, encoding).unwrap().text.len(),
            TEXT_LIMIT
        );
    }
    for bom in [[0xff, 0xfe], [0xfe, 0xff]] {
        let mut encoder = GzBuilder::new().write(Vec::new(), Compression::fast());
        encoder.write_all(&bom).unwrap();
        let unit = if bom[0] == 0xff { [b'a', 0] } else { [0, b'a'] };
        for _ in 0..256 {
            encoder.write_all(&unit.repeat(TEXT_LIMIT / 256)).unwrap();
        }
        let text = STANDARD.encode(encoder.finish().unwrap());
        assert_eq!(decompress(&text, 3).unwrap().text.len(), TEXT_LIMIT);
    }
    let gb18030 = "\u{80}".repeat(TEXT_LIMIT / 2);
    let encoded = compress(&gb18030, 2, 6);
    assert_eq!(decompress(&encoded.text, 2).unwrap().text, gb18030);
    assert!(process(&(boundary + "a"), false, 0, 6, || Ok(())).is_err());
    assert!(decompress(&"A".repeat(BASE64_LIMIT + 1), 0).is_err());
    let mut encoder = GzBuilder::new().write(Vec::new(), Compression::fast());
    encoder.write_all(&vec![b'a'; RAW_LIMIT + 1]).unwrap();
    let bomb = STANDARD.encode(encoder.finish().unwrap());
    assert!(decompress(&bomb, 0).is_err());
    assert!(decompress(&bomb, 3).is_err());
    // GBK 字节未超上限时，UTF-8 解码后的膨胀也必须受限
    let mut encoder = GzBuilder::new().write(Vec::new(), Compression::fast());
    encoder
        .write_all(&[0xd6, 0xd0].repeat(TEXT_LIMIT / 3 + 1))
        .unwrap();
    assert!(decompress(&STANDARD.encode(encoder.finish().unwrap()), 1).is_err());
    let mut checks = 0;
    assert!(
        process(&"a".repeat(100_000), false, 0, 6, || {
            checks += 1;
            if checks > 3 {
                Err(Issue::new("tool.cancelled"))
            } else {
                Ok(())
            }
        })
        .is_err()
    );
    assert!(checks > 3);
}
