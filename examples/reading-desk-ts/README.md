# Reading Desk TypeScript example

This separate SDK application exercises the Reading Desk layout and private
state. It starts with a bundled two-entry sample. Use **Next article** and
**Collect**, then **Stack panels**. Close and reopen the same project to see the
collection and layout again. **Reset layout** restores columns and keeps the
collection. The application needs only its declared `storage.app` permission.

External export controls are disabled. The example has no argument-to-file
mapping, external export, task journal, or access to the original Reading Desk
state. The original native example and its acceptance remain separate.

## Build and launch

Use the SDK package and DevHost kit produced from the same repository revision.
Install the example's dependencies in an isolated working copy, selecting that
SDK package if it is not available via the configured registry:

```sh
cd examples/reading-desk-ts
npm install --no-package-lock --no-save "$CAVETTO_SDK_TARBALL"
npm run typecheck
npm run build -- --profile=debug
npm test
```

The build produces `dist/app.debug.js`, its manifest and source map. With
`CAVETTO_DEV_HOME` set to the matching kit, run `npm run dev -- --no-watch`.
Start again from the same project path, app ID and host state root to verify
private restoration. For Web Preview use `npm run dev -- --web --no-watch`,
open the printed loopback URL and wait for the first painted frame. Web Preview
and native use separate private stores.

`npm test` runs the compiled application in a JavaScript VM with a test
implementation of the host capability and Scene sink. Native paint, physical
input and the host's on-disk store require a real host session.
