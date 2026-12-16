use crate::tools::{Issue, Jobs, TEXT_LIMIT};
use crate::{AppWindow, Lorem, Tools};
use rand::{Rng, SeedableRng, rngs::OsRng, rngs::StdRng};
use slint::ComponentHandle;

const JOB: &str = "lorem";
const PREFIX: [&str; 5] = ["Lorem", "ipsum", "dolor", "sit", "amet"];
const WORDS: &[&str] = &[
    "lorem",
    "ipsum",
    "dolor",
    "sit",
    "amet",
    "consectetur",
    "adipiscing",
    "elit",
    "sed",
    "eiusmod",
    "tempor",
    "incididunt",
    "labore",
    "dolore",
    "magna",
    "aliqua",
    "enim",
    "minim",
    "veniam",
    "quis",
    "nostrud",
    "exercitation",
    "ullamco",
    "laboris",
    "nisi",
    "aliquip",
    "commodo",
    "consequat",
    "duis",
    "aute",
    "irure",
    "reprehenderit",
    "voluptate",
    "velit",
    "esse",
    "cillum",
    "fugiat",
    "nulla",
    "pariatur",
    "excepteur",
    "sint",
    "occaecat",
    "cupidatat",
    "proident",
    "sunt",
    "culpa",
    "officia",
    "deserunt",
    "mollit",
    "anim",
    "vitae",
    "mauris",
    "rhoncus",
    "aenean",
    "porta",
    "justo",
    "arcu",
    "pellentesque",
    "habitant",
    "morbi",
    "tristique",
    "senectus",
    "netus",
    "malesuada",
    "fames",
    "turpis",
    "egestas",
    "integer",
    "posuere",
    "erat",
    "ante",
    "dapibus",
    "diam",
    "iaculis",
    "cras",
    "mattis",
    "purus",
    "fermentum",
    "vestibulum",
    "ligula",
    "nibh",
    "tellus",
    "semper",
    "condimentum",
    "risus",
    "donec",
    "facilisis",
    "lectus",
    "pulvinar",
    "sapien",
    "gravida",
    "lacinia",
    "vivamus",
    "sagittis",
    "lacus",
    "vel",
    "augue",
    "laoreet",
    "rutrum",
    "faucibus",
    "suscipit",
    "curabitur",
    "blandit",
    "tempus",
    "porttitor",
    "orci",
    "ornare",
    "quam",
    "venenatis",
    "natoque",
    "penatibus",
    "magnis",
    "montes",
];

#[derive(Clone, Copy)]
struct Options {
    kind: i32,
    count: usize,
    prefix: bool,
}

impl Options {
    fn parse(kind: i32, count: &str, prefix: bool) -> Result<Self, Issue> {
        let max = match kind {
            0 => 1000,
            1 => 100_000,
            2 => 10_000,
            _ => return Err(Issue::new("tool.invalid")),
        };
        let min = if kind == 1 && prefix { 5 } else { 1 };
        let count = count
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|n| (min..=max).contains(n))
            .ok_or_else(|| {
                Issue::new("lorem.bad_count")
                    .with("min", min)
                    .with("max", max)
            })?;
        Ok(Self {
            kind,
            count,
            prefix,
        })
    }
}

// 每次追加前检查容量，生成过程中不临时构造超出文本上限的结果
fn append(output: &mut String, text: &str) -> Result<(), Issue> {
    if text.len() > TEXT_LIMIT.saturating_sub(output.len()) {
        return Err(Issue::new("tool.limit"));
    }
    output.push_str(text);
    Ok(())
}

fn sentence(
    output: &mut String,
    prefix: bool,
    rng: &mut impl Rng,
    check: &mut impl FnMut() -> Result<(), Issue>,
) -> Result<(), Issue> {
    let count = rng.gen_range(8..=20);
    let comma = if count > 12 {
        rng.gen_range(5..count - 3)
    } else {
        usize::MAX
    };
    let opening = PREFIX
        .into_iter()
        .take(if prefix { PREFIX.len() } else { 0 });
    let words = opening
        .chain(std::iter::repeat_with(|| {
            WORDS[rng.gen_range(0..WORDS.len())]
        }))
        .take(count);
    for (i, word) in words.enumerate() {
        check()?;
        if i > 0 {
            append(output, " ")?;
        }
        if i == 0 {
            let mut capitalized = word.to_owned();
            capitalized[..1].make_ascii_uppercase();
            append(output, &capitalized)?;
        } else {
            append(output, word)?;
        }
        if i == comma {
            append(output, ",")?;
        }
    }
    append(output, ".")
}

fn generate(
    options: Options,
    rng: &mut impl Rng,
    mut check: impl FnMut() -> Result<(), Issue>,
) -> Result<String, Issue> {
    let mut output = String::new();
    match options.kind {
        1 => {
            let opening = PREFIX
                .into_iter()
                .take(if options.prefix { PREFIX.len() } else { 0 });
            let words = opening
                .chain(std::iter::repeat_with(|| {
                    WORDS[rng.gen_range(0..WORDS.len())]
                }))
                .take(options.count);
            for (i, word) in words.enumerate() {
                check()?;
                if i > 0 {
                    append(&mut output, " ")?;
                }
                append(&mut output, word)?;
            }
        }
        0 | 2 => {
            for block in 0..options.count {
                check()?;
                if block > 0 {
                    append(&mut output, if options.kind == 0 { "\n\n" } else { " " })?;
                }
                let sentences = if options.kind == 0 {
                    rng.gen_range(3..=7)
                } else {
                    1
                };
                for index in 0..sentences {
                    if index > 0 {
                        append(&mut output, " ")?;
                    }
                    sentence(
                        &mut output,
                        options.prefix && block == 0 && index == 0,
                        rng,
                        &mut check,
                    )?;
                }
            }
        }
        _ => return Err(Issue::new("tool.invalid")),
    }
    Ok(output)
}

pub fn install(app: &AppWindow, jobs: &Jobs) {
    let ui = app.global::<Lorem>();
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_changed(move || {
        worker.cancel(JOB);
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<Lorem>();
            ui.set_busy(false);
            ui.set_stale(!ui.get_result().is_empty());
            ui.set_error(Default::default());
            app.global::<Tools>().invoke_settings();
        }
    });
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_cancel(move || {
        worker.cancel(JOB);
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<Lorem>();
            ui.set_busy(false);
            ui.set_stale(!ui.get_result().is_empty());
            ui.set_error(Issue::new("tool.cancelled").text(&app));
        }
    });
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_clear(move || {
        worker.cancel(JOB);
        if let Some(app) = weak.upgrade() {
            let ui = app.global::<Lorem>();
            ui.set_busy(false);
            ui.set_result(Default::default());
            ui.set_stale(false);
            ui.set_error(Default::default());
        }
    });
    let weak = app.as_weak();
    let worker = jobs.clone();
    ui.on_generate(move || {
        let Some(app) = weak.upgrade() else {
            return;
        };
        let ui = app.global::<Lorem>();
        worker.cancel(JOB);
        ui.set_busy(false);
        ui.set_stale(!ui.get_result().is_empty());
        ui.set_error(Default::default());
        let options = match Options::parse(ui.get_kind(), &ui.get_count(), ui.get_prefix()) {
            Ok(options) => options,
            Err(error) => {
                ui.set_error(error.text(&app));
                return;
            }
        };
        app.global::<Tools>().invoke_settings();
        ui.set_busy(true);
        worker.run(
            JOB,
            move |token| {
                let mut rng = StdRng::from_rng(OsRng).map_err(|_| Issue::new("lorem.random"))?;
                generate(options, &mut rng, || token.check())
            },
            |app, result| {
                let ui = app.global::<Lorem>();
                ui.set_busy(false);
                match result {
                    Ok(text) => {
                        ui.set_result(text.into());
                        ui.set_stale(false);
                    }
                    Err(error) => ui.set_error(error.text(app)),
                }
            },
        );
    });
}

pub(crate) fn self_check() -> Result<(), Issue> {
    let mut rng = StdRng::seed_from_u64(42);
    for kind in [0, 1, 2] {
        for prefix in [false, true] {
            let count = if kind == 1 && prefix { 5 } else { 1 };
            let options = Options::parse(kind, &count.to_string(), prefix)?;
            let text = generate(options, &mut rng, || Ok(()))?;
            let valid_count = match kind {
                0 => text.split("\n\n").count() == count && text.ends_with('.'),
                1 => text.split_whitespace().count() == count,
                _ => text.matches('.').count() == count && text.ends_with('.'),
            };
            if !valid_count
                || text.len() > TEXT_LIMIT
                || (prefix && !text.starts_with("Lorem ipsum dolor sit amet"))
            {
                return Err(Issue::new("tool.failed"));
            }
        }
    }
    for (kind, count, prefix) in [(0, "1001", true), (1, "4", true), (2, "10001", false)] {
        if Options::parse(kind, count, prefix).is_ok() {
            return Err(Issue::new("tool.failed"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(kind: i32, count: &str, prefix: bool) -> String {
        generate(
            Options::parse(kind, count, prefix).unwrap(),
            &mut StdRng::seed_from_u64(42),
            || Ok(()),
        )
        .unwrap()
    }

    #[test]
    fn counts_words_and_prefix_without_extra_punctuation() {
        assert_eq!(sample(1, "5", true), "Lorem ipsum dolor sit amet");
        assert_eq!(sample(1, "1", false).split_whitespace().count(), 1);
        for (count, prefix) in [(6, true), (100_000, true), (100_000, false)] {
            let text = sample(1, &count.to_string(), prefix);
            assert_eq!(text.split_whitespace().count(), count);
            assert!(!text.contains(['.', ',', '\n']));
            assert!(text.len() <= TEXT_LIMIT);
            assert_eq!(text.starts_with("Lorem ipsum dolor sit amet"), prefix);
        }
    }

    #[test]
    fn produces_exact_complete_sentences_and_varied_paragraphs() {
        for prefix in [false, true] {
            for count in [1, 7, 10_000] {
                let text = sample(2, &count.to_string(), prefix);
                assert_eq!(text.matches('.').count(), count);
                assert!(!text.contains('\n'));
                assert!(text.split(". ").all(|s| s.starts_with(char::is_uppercase)));
                assert!(text.ends_with('.'));
                assert_eq!(text.starts_with("Lorem ipsum dolor sit amet"), prefix);
                assert!(text.len() <= TEXT_LIMIT);
            }
            let text = sample(0, "1000", prefix);
            let paragraphs: Vec<_> = text.split("\n\n").collect();
            assert_eq!(paragraphs.len(), 1000);
            assert!(
                paragraphs
                    .iter()
                    .all(|p| p.ends_with('.') && (3..=7).contains(&p.matches('.').count()))
            );
            assert!(
                paragraphs
                    .windows(2)
                    .any(|pair| pair[0].len() != pair[1].len())
            );
            assert_eq!(
                text.matches("Lorem ipsum dolor sit amet").count(),
                usize::from(prefix)
            );
            assert!(text.len() <= TEXT_LIMIT);
        }
    }

    #[test]
    fn rejects_conflicting_counts_and_checks_cancellation_and_size() {
        assert!(Options::parse(1, "4", false).is_ok());
        assert!(Options::parse(1, "4", true).is_err());
        assert!(Options::parse(1, "1001", true).is_ok());
        assert!(Options::parse(0, "1001", true).is_err());
        for (kind, value, prefix) in [
            (0, "0", true),
            (0, "1001", true),
            (1, "4", true),
            (1, "100001", false),
            (2, "10001", true),
            (2, "bad", false),
            (3, "1", true),
        ] {
            assert!(Options::parse(kind, value, prefix).is_err());
        }
        let options = Options::parse(1, "100", false).unwrap();
        let mut calls = 0;
        let result = generate(options, &mut StdRng::seed_from_u64(1), || {
            calls += 1;
            if calls == 4 {
                Err(Issue::new("tool.cancelled"))
            } else {
                Ok(())
            }
        });
        assert!(result.is_err());
        assert_eq!(calls, 4);
        let mut text = "x".repeat(TEXT_LIMIT - 1);
        assert!(append(&mut text, "xx").is_err());
        assert_eq!(text.len(), TEXT_LIMIT - 1);
    }
}
