use std::collections::BTreeMap;
use std::path::Path;

const SUITES: [(&str, &str); 10] = [
    ("ab", "ab"),
    ("cd", "cd"),
    ("ef", "ef"),
    ("gh", "gh"),
    ("il", "ijkl"),
    ("mo", "mno"),
    ("pr", "pqr"),
    ("s", "s"),
    ("tv", "tuv"),
    ("wz", "wxyz"),
];

#[test]
fn every_test_module_is_declared_once_in_the_suite_for_its_initial() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut expected = BTreeMap::<&str, Vec<String>>::new();
    for entry in std::fs::read_dir(&tests).expect("tests directory is readable") {
        let path = entry.expect("tests entry is readable").path();
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if name.starts_with("suite_") {
            continue;
        }
        let initial = name.chars().next().unwrap();
        let (suite, _) = SUITES
            .iter()
            .find(|(_, initials)| initials.contains(initial))
            .unwrap_or_else(|| panic!("tests/{name}.rs has no suite"));
        expected
            .entry(suite)
            .or_default()
            .push(format!("mod {name};"));
    }
    for (suite, _) in SUITES {
        let path = tests.join(format!("suite_{suite}.rs"));
        let source = std::fs::read_to_string(&path).expect("suite is readable");
        let mut declared = source
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let mut wanted = expected.remove(suite).unwrap_or_default();
        wanted.push("mod support;".to_owned());
        declared.sort();
        wanted.sort();
        assert_eq!(declared, wanted, "{}", path.display());
    }
}
