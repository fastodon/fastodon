use crate::case_folding::{folded_char, max_expansion_len};
use crate::posix;

#[derive(Debug, Clone, PartialEq, Eq)]
struct FoldedText {
    characters: Vec<char>,
    offsets: Vec<usize>,
}

impl FoldedText {
    fn new(characters: impl IntoIterator<Item = char>, count: usize) -> Self {
        let mut folded = Vec::with_capacity(count);
        let mut offsets = Vec::with_capacity(count + 1);

        for character in characters {
            offsets.push(folded.len());
            match folded_char(character) {
                Some(value) => folded.extend(value.chars()),
                None => folded.push(character),
            }
        }
        offsets.push(folded.len());

        Self {
            characters: folded,
            offsets,
        }
    }

    fn range(&self, start: usize, end: usize) -> &[char] {
        &self.characters[self.offsets[start]..self.offsets[end]]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub start: usize,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchText {
    characters: Vec<char>,
    folded: FoldedText,
}

impl SearchText {
    pub fn new(text: &str) -> Self {
        let characters: Vec<char> = text.chars().collect();
        let folded = FoldedText::new(characters.iter().copied(), characters.len());
        Self { characters, folded }
    }

    pub fn text_in_range(&self, start: usize, end: usize) -> String {
        self.characters[start..end].iter().collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keyword {
    pattern_len: usize,
    folded: FoldedText,
    leading: bool,
    trailing: bool,
}

impl Keyword {
    pub fn new(keyword: impl AsRef<str>, whole_word: bool) -> Self {
        let keyword = keyword.as_ref();
        let pattern_len = keyword.chars().count();
        let folded = FoldedText::new(keyword.chars(), pattern_len);
        let leading = whole_word && keyword.chars().next().is_some_and(posix::is_word);
        let trailing = whole_word && keyword.chars().next_back().is_some_and(posix::is_word);

        Self {
            pattern_len,
            folded,
            leading,
            trailing,
        }
    }

    pub fn find(&self, text: &str) -> Option<Match> {
        self.find_in(&SearchText::new(text))
    }

    pub fn find_in(&self, subject: &SearchText) -> Option<Match> {
        self.find_range_in(subject).map(|(start, end)| Match {
            start,
            text: subject.text_in_range(start, end),
        })
    }

    pub fn find_range_in(&self, subject: &SearchText) -> Option<(usize, usize)> {
        let limit = max_expansion_len();
        let width = self.pattern_len * limit + 1;
        let mut stack = Vec::new();
        let mut visited = vec![usize::MAX; (self.pattern_len + 1) * width];

        for start in 0..=subject.characters.len() {
            if self.leading && !is_boundary(&subject.characters, start) {
                continue;
            }

            stack.clear();
            stack.push((0, start));

            while let Some((pattern_at, subject_at)) = stack.pop() {
                let seen = &mut visited[pattern_at * width + subject_at - start];
                if *seen == start {
                    continue;
                }
                *seen = start;

                if pattern_at == self.pattern_len {
                    if self.trailing && !is_boundary(&subject.characters, subject_at) {
                        continue;
                    }

                    return Some((start, subject_at));
                }

                if subject_at < subject.characters.len() {
                    for take in (2..=limit).rev() {
                        if pattern_at + take > self.pattern_len {
                            continue;
                        }

                        if folded_range_eq(
                            &self.folded,
                            pattern_at,
                            pattern_at + take,
                            &subject.folded,
                            subject_at,
                        ) {
                            stack.push((pattern_at + take, subject_at + 1));
                        }
                    }
                }

                for take in (1..=limit).rev() {
                    if subject_at + take > subject.characters.len() {
                        continue;
                    }

                    if folded_range_eq(
                        &subject.folded,
                        subject_at,
                        subject_at + take,
                        &self.folded,
                        pattern_at,
                    ) {
                        stack.push((pattern_at + 1, subject_at + take));
                    }
                }
            }
        }

        None
    }

    pub fn matches(&self, text: &str) -> bool {
        self.find_range_in(&SearchText::new(text)).is_some()
    }
}

fn folded_range_eq(
    folded: &FoldedText,
    start: usize,
    end: usize,
    expected: &FoldedText,
    expected_index: usize,
) -> bool {
    folded.range(start, end) == expected.range(expected_index, expected_index + 1)
}

fn is_boundary(subject: &[char], index: usize) -> bool {
    let before = index
        .checked_sub(1)
        .and_then(|position| subject.get(position))
        .is_some_and(|&character| posix::is_word(character));
    let after = subject
        .get(index)
        .is_some_and(|&character| posix::is_word(character));

    before != after
}
