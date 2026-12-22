# Preview SourceLookup fixture

Build this application with the repository's normal debug SDK compiler, using a
project-local installation of the matching `@cavetto/sdk` package and `solid-js`.
The compiler must retain its normal project-root import restriction. The fixture
declares no capabilities and intentionally contains three distinct `main.tsx`
source paths. Do not flatten those source paths in either the build or test.

Run `tools/e2e/run-web-preview-source.py` with explicit `--bridge`, `--cli`,
`--web-root`, `--project`, `--candidate`, and a new `--out` directory. The web-root
must be a default-feature standalone Preview stage, including its
`source-inputs.json` artifact receipt; a formal Static Web package is separate.
The project must contain `dist/app.debug.js`, its source map and manifest.

The test opens a real Chromium canvas, uses the normal authenticated Native CLI
for source queries and a Controller action, and checks segment boundaries, line
filtering, all same-basename candidates, Observer denials, and retired/remounted
component identity. Disposable role tokens stay in private process environment
and readiness files. The private Bridge log may contain connection descriptors;
do not publish it. This is Preview evidence, not desktop-window acceptance or
public SDK installer/distribution acceptance.

`tools/e2e/run-web-preview-recording.py` uses the same arguments and fixture for
CLI `record start` → actual Canvas `host.input` → isolated native replay. It
observes real replay Scene nodes through the bounded read-only `scene` query,
checks that each fresh VM starts at zero, and retains private journal input
separately from a redacted `.cavtrace`. The script temporarily renames its own
fixture bundle after activation, restores it in `finally`, and verifies its
original digest. Use a disposable project copy with no concurrent writer.
Ordinary physical user-input auto-recording is a separate unverified lifecycle.
