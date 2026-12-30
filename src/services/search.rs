use std::collections::BTreeSet;

// 词项只在构建索引时归一化，记录的顺序就是同分时的导航顺序
#[derive(Default)]
pub struct Index<T> {
    entries: Vec<(T, BTreeSet<String>)>,
}

impl<T: Clone> Index<T> {
    pub fn add<'a>(&mut self, target: T, candidates: impl IntoIterator<Item = &'a str>) {
        let mut terms = BTreeSet::new();
        for candidate in candidates {
            let full = normalize(candidate);
            if full.is_empty() {
                continue;
            }
            // 同一归一化文本可能有不同分词，缩写仍需逐个收集
            terms.insert(full);
            let pinyin = crate::platform::pinyin::romanize(candidate);
            if let Some(text) = &pinyin {
                terms.insert(normalize(text));
            }
            let initials: String = pinyin
                .as_deref()
                .unwrap_or(candidate)
                .split_whitespace()
                .filter_map(|word| word.chars().next())
                .collect();
            if initials.chars().count() > 1 {
                terms.insert(normalize(&initials));
            }
        }
        self.entries.push((target, terms));
    }

    pub fn search(&self, query: &str) -> Vec<T> {
        let query = normalize(query);
        if query.is_empty() {
            return self
                .entries
                .iter()
                .map(|(target, _)| target.clone())
                .collect();
        }
        let mut matches = Vec::new();
        for (target, terms) in &self.entries {
            let score = terms.iter().map(|term| match_score(&query, term)).min();
            if let Some(score) = score.filter(|&score| score != u8::MAX) {
                matches.push((score, target));
            }
        }
        matches.sort_by_key(|&(score, _)| score);
        matches
            .into_iter()
            .map(|(_, target)| target.clone())
            .collect()
    }
}

fn normalize(value: &str) -> String {
    value
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|ch| ch.is_alphanumeric())
        .collect()
}

fn match_score(query: &str, candidate: &str) -> u8 {
    if query == candidate {
        0
    } else if candidate.starts_with(query) {
        1
    } else if candidate.contains(query) {
        2
    } else if fuzzy_match(query, candidate) {
        3
    } else {
        u8::MAX
    }
}

fn fuzzy_match(query: &str, candidate: &str) -> bool {
    let query: Vec<_> = query.chars().collect();
    let candidate: Vec<_> = candidate.chars().collect();
    // 三字符硬件缩写（如 GPU）不做容错，避免与无关拼音前缀相撞
    if query.len() < 4 || candidate.len() < 4 {
        return false;
    }
    let threshold = (query.len() / 4).max(1);
    let shortest = query.len().saturating_sub(threshold).max(1);
    let longest = (query.len() + threshold).min(candidate.len());
    for length in shortest..=longest {
        for window in candidate.windows(length) {
            if edit_distance(&query, window, threshold) <= threshold {
                return true;
            }
        }
    }
    false
}

fn edit_distance(left: &[char], right: &[char], cutoff: usize) -> usize {
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];
    for (row, left_char) in left.iter().enumerate() {
        current[0] = row + 1;
        let mut minimum = current[0];
        for (column, right_char) in right.iter().enumerate() {
            current[column + 1] = (previous[column + 1] + 1)
                .min(current[column] + 1)
                .min(previous[column] + usize::from(left_char != right_char));
            minimum = minimum.min(current[column + 1]);
        }
        if minimum > cutoff {
            return cutoff + 1;
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_matches_and_preserves_registration_order_on_ties() {
        let mut index = Index::default();
        index.add("z", ["my tools"]);
        index.add("a", ["tools menu"]);
        index.add("c", ["tool"]);
        index.add("b", ["tool box"]);
        index.add("d", ["toll"]);
        assert_eq!(index.search(" TOOL "), ["c", "a", "b", "z", "d"]);
        assert_eq!(index.search(""), ["z", "a", "c", "b", "d"]);
        assert_eq!(index.search("tb"), ["b"]);
        assert!(index.search("xyz").is_empty());
    }

    #[test]
    fn normalized_aliases_keep_their_word_initials() {
        let mut index = Index::default();
        index.add("toolbox", ["toolbox", "tool box"]);
        index.add("toolmenu", ["tool menu", "toolmenu"]);
        assert_eq!(index.search("tb"), ["toolbox"]);
        assert_eq!(index.search("tm"), ["toolmenu"]);
        assert_eq!(index.search("toolbox"), ["toolbox"]);
    }
}
