"""Local SDK init write plan. Only fixed, reviewed source is materialized."""
from sdk_init_lab import replace
HELPERS=r'''interface CreatedPath {
  path: string;
  dev: bigint;
  ino: bigint;
}

async function samePath(entry: CreatedPath, directory: boolean): Promise<boolean> {
  const now = await fs.lstat(entry.path, { bigint: true });
  return now.dev === entry.dev && now.ino === entry.ino &&
    (directory ? now.isDirectory() : now.isFile() && now.nlink === 1n);
}

async function createProject(directory: string, files: Record<string, Buffer>): Promise<void> {
  // Never acquire or clean up a directory that existed before this invocation.
  await fs.mkdir(directory);
  const directories: CreatedPath[] = [];
  const created: (CreatedPath & { bytes: Buffer; written: number })[] = [];
  try {
    for (const dir of [directory, path.join(directory, "src")]) {
      if (dir !== directory) await fs.mkdir(dir);
      const { dev, ino } = await fs.lstat(dir, { bigint: true });
      directories.push({ path: dir, dev, ino });
    }
    for (const [name, bytes] of Object.entries(files)) {
      const file = path.join(directory, name);
      const handle = await fs.open(file, "wx");
      try {
        const { dev, ino } = await handle.stat({ bigint: true });
        const entry = { path: file, dev, ino, bytes, written: 0 };
        created.push(entry);
        while (entry.written < bytes.length) {
          const offset = entry.written;
          const { bytesWritten } = await handle.write(bytes, offset, bytes.length - offset, offset);
          if (!bytesWritten) throw new Error("No progress writing " + name);
          entry.written += bytesWritten;
        }
      } catch (error) {
        await handle.close().catch(() => {});
        throw error;
      }
      await handle.close();
    }
  } catch (error) {
    // Preserve edits, replacements and unrelated files. An uncertain cleanup leaves
    // the path for manual inspection instead of recursively removing a project.
    let removed = false;
    for (const entry of created.reverse()) {
      try {
        for (const dir of directories) {
          if (!await samePath(dir, true)) throw new Error("Directory changed");
        }
        if (!await samePath(entry, false)) continue;
        const contents = await fs.readFile(entry.path);
        if (contents.equals(entry.bytes.subarray(0, entry.written)) && await samePath(entry, false)) {
          await fs.unlink(entry.path);
        }
      } catch {
        // The original failure stays authoritative. A nonempty directory is reported below.
      }
    }
    for (const dir of directories.reverse()) {
      try {
        if (!await samePath(dir, true)) break;
        await fs.rmdir(dir.path);
        if (dir.path === directory) removed = true;
      } catch {
        break;
      }
    }
    if (!removed) {
      const reason = error instanceof Error ? error.message : "Initialization failed";
      throw new Error(reason + ". Inspect the remaining project at " + directory, { cause: error });
    }
    throw error;
  }
}

'''
CREATE=r'''  const template = await fs.readFile(new URL("./notes.tsx", import.meta.url));
  if (!template.length) throw new Error("Empty SDK project template");
  await createProject(directory, {
    "src/main.tsx": template,
    "cavetto.json": Buffer.from(json(config)),
    "tsconfig.json": Buffer.from(json(tsconfig)),
    ".gitignore": Buffer.from("node_modules/\ndist/\n.cavetto/\n"),
    "package.json": Buffer.from(json(project)),
  });
'''
def transform(source):
    marker='async function init(args: readonly string[]): Promise<void> {'
    text=replace(source,marker,HELPERS+marker)
    a=text.index('  // A new directory is the ownership boundary.')
    b=text.index('  console.log("Created ',a)
    return text[:a]+CREATE+text[b:]
