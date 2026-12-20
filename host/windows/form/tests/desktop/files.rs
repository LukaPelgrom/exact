use super::*;

#[test]
fn seeded_open_gives_each_note_one_window() {
    let parse = |raw: &str| selection(&raw.encode_utf16().collect::<Vec<_>>());
    let first = PathBuf::from(r"C:\Notes\Lunch plan.md");
    let second = PathBuf::from(r"C:\Notes\買物.MD");
    assert_eq!(parse("C:\\Notes\\Lunch plan.md\0\0"), [first.clone()]);
    let names = parse("C:\\Notes\0Lunch plan.md\0買物.MD\0Lunch plan.md\0\0");
    let mut opened = Vec::new();
    let primary = distribute(names, |path| {
        opened.push(path.to_owned());
        Ok(())
    })
    .unwrap();
    assert_eq!(primary, Some(first.clone()));
    assert_eq!(opened, [second.clone()]);
    assert_eq!(distribute(vec![], |_| panic!("cancelled")).unwrap(), None);
    let failure = distribute(vec![first.clone(), second.clone()], |_| {
        Err(std::io::Error::other("launch failed"))
    });
    assert!(failure.unwrap_err().contains("買物.MD"));
    let mut paths = vec![first, second];
    paths.push(PathBuf::from("wrong.txt"));
    assert!(distribute(paths, |_| panic!("partial launch")).is_err());
    let paths = (0..9).map(|i| PathBuf::from(format!("{i}.md"))).collect();
    assert!(distribute(paths, |_| panic!("unbounded launch")).is_err());
}
