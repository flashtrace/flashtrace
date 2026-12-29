mod common;

use common::TempDirectory;

#[test]
fn directories_with_the_same_prefix_are_cleaned_up_independently() {
    // given
    let prefix = "flashtrace-collision";
    let first = TempDirectory::create(prefix);
    let marker = first.path().join("marker");
    std::fs::write(&marker, "keep").unwrap();

    // when
    let second = TempDirectory::create(prefix);
    let second_path = second.path().to_path_buf();
    drop(second);

    // then
    assert_ne!(first.path(), second_path);
    assert!(!second_path.try_exists().unwrap());
    assert_eq!(std::fs::read_to_string(marker).unwrap(), "keep");
}
