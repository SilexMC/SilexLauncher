use super::SemVer;

#[test]
fn parses_standard_and_prefixed_versions() {
    let a = SemVer::parse("v0.1.0-alpha.0").unwrap();
    assert_eq!(a.major, 0);
    assert_eq!(a.minor, 1);
    assert_eq!(a.patch, 0);
    assert!(a.is_prerelease());
    assert_eq!(a.to_string(), "0.1.0-alpha.0");

    let b = SemVer::parse("V1.2.3+20261227").unwrap();
    assert!(!b.is_prerelease());
    assert_eq!(b.to_string(), "1.2.3");

    assert!(SemVer::parse("invalid").is_none());
    assert!(SemVer::parse("1.2.3-").is_none());
    assert!(SemVer::parse("1.2.3-alpha..1").is_none());
}

#[test]
fn compares_semver_precedence_correctly() {
    let order = [
        "0.1.0-alpha.0",
        "0.1.0-alpha.1",
        "0.1.0-alpha.2",
        "0.1.0-alpha.10",
        "0.1.0-beta.1",
        "0.1.0-rc.1",
        "0.1.0",
        "0.1.1",
        "0.2.0-alpha.0",
        "0.2.0",
        "1.0.0",
    ];

    for pair in order.windows(2) {
        let left = SemVer::parse(pair[0]).unwrap();
        let right = SemVer::parse(pair[1]).unwrap();
        assert!(left < right, "expected {} < {} to hold", pair[0], pair[1]);
    }
}
