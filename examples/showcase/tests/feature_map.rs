//! The feature map of the showcase's README names the line of each feature. This test checks each
//! one.

use std::fs;

#[test]
fn each_line_of_the_feature_map_has_its_code() {
    let read = |path: &str| {
        let path = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
        fs::read_to_string(&path).unwrap_or_else(|_| panic!("{path} is readable"))
    };
    let readme = read("README.md");
    let mut rows = 0;
    for row in readme.lines().filter(|row| row.starts_with("| ")).skip(2) {
        let cells: Vec<&str> = row
            .split('|')
            .map(|cell| cell.trim().trim_matches('`'))
            .collect();
        let (place, code) = (cells[2], cells[3]);
        let (path, line) = place.split_once(':').expect("a path and a line");
        let text = read(path);
        let at = line.parse::<usize>().expect("a line number") - 1;
        let found = text.lines().position(|line| line.contains(code));
        assert!(
            text.lines().nth(at).is_some_and(|line| line.contains(code)),
            "\nREADME.md says that `{code}` is at {place}. It is at line {:?}. Change the map.\n",
            found.map(|index| index + 1),
        );
        rows += 1;
    }
    assert!(rows > 10, "the feature map has {rows} rows");
}
