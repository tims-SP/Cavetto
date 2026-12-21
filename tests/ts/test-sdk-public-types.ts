// Public consumers resolve package.json "types", while many in-tree tests import src.
// Both views must admit the same methods and signatures.
import type { CavettoTestSdkClient as Public } from "@cavetto/test-sdk";
import type { CavettoTestSdkClient as Source } from "../../packages/cavetto-test-sdk/src/index.ts";

type CheckClient<Expected, Actual extends Expected> = Actual;
export type DeclaredClient = CheckClient<Source, Public>;
export type ImplementedClient = CheckClient<Public, Source>;
