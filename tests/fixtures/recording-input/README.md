# Physical recording fixture

Build this public SDK application normally in a disposable project with regular
project-local dependencies. It declares no capabilities. `Input` displays the
text from real keyboard input; the two counter buttons let the actual replay
Scene prove exact activations rather than trusting UI/CLI action summaries.

`tools/e2e/run-web-preview-physical-recording.py` takes the same explicit artifact
arguments as the SourceLookup runner. It uses trusted browser pointer/keyboard
input, interleaves a normal CLI Canvas action, exercises pointer cancellation
through Chromium's input API, and checks isolated replay Scene nodes. A scoped
poll-network failure verifies incomplete finalization and a fresh recording
recovery. Private journal files remain separate from the redacted read-only trace.
Source-only compilation of this fixture does not prove physical GUI acceptance.
