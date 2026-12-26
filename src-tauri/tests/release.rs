#[test]
fn release_requires_both_portable_packages() {
    let workflow = include_str!("../../.github/workflows/release.yml");
    let (build, publish) = workflow.split_once("\n  publish-flatpak:").unwrap();
    let pack = build
        .split("\n      - ")
        .find(|s| s.contains("scripts/package-portable.ps1"));
    let pack = pack.expect("build the portable ZIP on both Windows targets");
    assert!(!pack.contains("TOKEN"));
    assert!(!pack.contains("github.token"));
    for arch in ["x64", "arm64"] {
        assert!(publish.contains(&format!("_{arch}-portable.zip")));
    }
}

#[test]
fn offline_bundler_has_no_release_credentials() {
    let workflow = include_str!("../../.github/workflows/release.yml");
    let (_, build) = workflow.split_once("\n  build:").unwrap();
    let (build, _) = build.split_once("\n  flatpak:").unwrap();
    let mut steps = build.split("\n      - ");
    let job = steps.next().unwrap();
    let checkout = steps
        .clone()
        .find(|s| s.starts_with("uses: actions/checkout@"))
        .unwrap();
    let bundle = steps
        .find(|s| s.contains("tauri.offline.conf.json"))
        .unwrap();

    for scope in [job, bundle] {
        assert!(!scope.contains("GH_TOKEN"));
        assert!(!scope.contains("GITHUB_TOKEN"));
        assert!(!scope.contains("github.token"));
    }
    // checkout v4 otherwise leaves the job's token in the local Git config.
    assert!(checkout.contains("persist-credentials: false"));
}
