"use strict";
const { test, after } = require("node:test");
const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const root = path.join(__dirname, "..");
const hook = path.join(root, "scripts", "appimage-runtime-env.sh");
const read = (p) => fs.readFileSync(path.join(root, p), "utf8");

const tempDirs = [];
after(() => {
  for (const dir of tempDirs) fs.rmSync(dir, { recursive: true, force: true });
});

function fakeRoot({ files = [], dirs = [] } = {}) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "whatrust-appimage-"));
  tempDirs.push(dir);
  for (const file of files) {
    fs.mkdirSync(path.dirname(path.join(dir, file)), { recursive: true });
    fs.writeFileSync(path.join(dir, file), "");
  }
  for (const sub of dirs) fs.mkdirSync(path.join(dir, sub), { recursive: true });
  return dir;
}

function runHook(sysroot, env = {}) {
  const script =
    '. "$1"; printf \'%s\\n\' ' +
    '"${SSL_CERT_FILE:-}" "${CURL_CA_BUNDLE:-}" "${SSL_CERT_DIR:-}" ' +
    '"${GST_PLUGIN_SYSTEM_PATH_1_0:-}" "${GST_PLUGIN_SYSTEM_PATH:-}"';
  const result = spawnSync("sh", ["-c", script, "sh", hook], {
    encoding: "utf8",
    env: { PATH: process.env.PATH, WHATRUST_SYSROOT: sysroot, ...env },
  });
  assert.equal(result.status, 0, result.stderr);
  const [sslCertFile, curlCaBundle, sslCertDir, gst1, gst] = result.stdout
    .split("\n")
    .slice(0, 5);
  return { sslCertFile, curlCaBundle, sslCertDir, gst1, gst };
}

test("probes CA bundles for Debian, Fedora, openSUSE, Arch and NixOS", () => {
  const script = read("scripts/appimage-runtime-env.sh");
  for (const candidate of [
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/ssl/certs/ca-bundle.crt",
    "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
    "/etc/ssl/ca-bundle.pem",
    "/etc/ssl/cert.pem",
  ]) {
    assert.ok(script.includes(candidate), `hook does not probe ${candidate}`);
  }
});

test("uses Debian's CA bundle when several locations exist", () => {
  const sysroot = fakeRoot({
    files: [
      "/etc/ssl/certs/ca-certificates.crt",
      "/etc/pki/tls/certs/ca-bundle.crt",
    ],
  });
  const env = runHook(sysroot);
  assert.equal(
    env.sslCertFile,
    path.join(sysroot, "etc/ssl/certs/ca-certificates.crt"),
  );
  assert.equal(
    env.curlCaBundle,
    path.join(sysroot, "etc/ssl/certs/ca-certificates.crt"),
  );
  assert.equal(env.sslCertDir, path.join(sysroot, "etc/ssl/certs"));
});

test("falls back to Fedora's CA bundle", () => {
  const sysroot = fakeRoot({
    files: ["/etc/pki/tls/certs/ca-bundle.crt"],
  });
  const env = runHook(sysroot);
  assert.equal(
    env.sslCertFile,
    path.join(sysroot, "etc/pki/tls/certs/ca-bundle.crt"),
  );
});

test("falls back to openSUSE's CA bundle", () => {
  const sysroot = fakeRoot({
    files: ["/etc/ssl/certs/ca-bundle.crt"],
  });
  const env = runHook(sysroot);
  assert.equal(
    env.sslCertFile,
    path.join(sysroot, "etc/ssl/certs/ca-bundle.crt"),
  );
});

test("never overwrites certificate paths the user set", () => {
  const sysroot = fakeRoot({
    files: ["/etc/ssl/certs/ca-certificates.crt"],
  });
  const env = runHook(sysroot, {
    SSL_CERT_FILE: "/custom/root.pem",
    CURL_CA_BUNDLE: "/custom/curl.pem",
    SSL_CERT_DIR: "/custom/certs",
  });
  assert.equal(env.sslCertFile, "/custom/root.pem");
  assert.equal(env.curlCaBundle, "/custom/curl.pem");
  assert.equal(env.sslCertDir, "/custom/certs");
});

test("leaves certificate paths alone when no host bundle exists", () => {
  const sysroot = fakeRoot();
  const env = runHook(sysroot);
  assert.equal(env.sslCertFile, "");
  assert.equal(env.curlCaBundle, "");
  assert.equal(env.sslCertDir, "");
});

test("appends the host GStreamer plugin directory", () => {
  const sysroot = fakeRoot({ dirs: ["/usr/lib64/gstreamer-1.0"] });
  const env = runHook(sysroot);
  const expected = path.join(sysroot, "usr/lib64/gstreamer-1.0");
  assert.equal(env.gst1, expected);
  assert.equal(env.gst, expected);
});

test("keeps the bundle's GStreamer path and appends the host's", () => {
  const sysroot = fakeRoot({ dirs: ["/usr/lib64/gstreamer-1.0"] });
  const env = runHook(sysroot, {
    GST_PLUGIN_SYSTEM_PATH_1_0: "/bundle/plugins",
    GST_PLUGIN_SYSTEM_PATH: "/bundle/plugins",
  });
  const expected = path.join(sysroot, "usr/lib64/gstreamer-1.0");
  assert.equal(env.gst1, `/bundle/plugins:${expected}`);
  assert.equal(env.gst, `/bundle/plugins:${expected}`);
});

test("the AppImage repack installs and sources the host environment hook", () => {
  const script = read("scripts/strip-appimage-libs.sh");
  assert.match(script, /HOST_HOOK=whatrust-host-env\.sh/);
  assert.match(script, /appimage-runtime-env\.sh/);
  assert.ok(
    script.includes('source "$this_dir"/apprun-hooks/"\'"$HOST_HOOK"\'"'),
    "AppRun does not source the host environment hook",
  );
});

test("CI verifies Ogg/Opus voice notes and MP4/H.264 previews", () => {
  const script = read("scripts/check-gstreamer-codecs.sh");
  for (const element of ["oggdemux", "opusdec", "qtdemux", "avdec_h264"]) {
    assert.ok(script.includes(element), `codec check misses ${element}`);
  }
  assert.match(
    read(".github/workflows/check.yml"),
    /scripts\/check-gstreamer-codecs\.sh/,
  );
});
