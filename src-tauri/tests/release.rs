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
