// Spec: docs/specs/node-compat.md
// Install after encoding in application and ordinary Worker realms only.
const buffer = require("buffer");
require("./buffer-read.ts").installBufferRead(buffer.Buffer);
require("./buffer-write.ts").installBufferWrite(buffer.Buffer);
require("./buffer-fill.ts").installBufferFill(buffer.Buffer);
require("./buffer-inspect.ts").installBufferInspect(buffer);
