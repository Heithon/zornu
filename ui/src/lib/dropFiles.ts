export interface UploadEntry {
  file: File;
  relPath: string;
}

interface FsEntry {
  readonly isFile: boolean;
  readonly isDirectory: boolean;
  readonly name: string;
}

interface FsFileEntry extends FsEntry {
  file: (ok: (file: File) => void, err?: (error: DOMException) => void) => void;
}

interface FsDirReader {
  readEntries: (ok: (entries: FsEntry[]) => void, err?: (error: DOMException) => void) => void;
}

interface FsDirEntry extends FsEntry {
  createReader: () => FsDirReader;
}

function normalizeRel(raw: string): string {
  return raw.replace(/\\/g, "/").replace(/^\/+/, "");
}

export function entriesFromFiles(files: readonly File[]): UploadEntry[] {
  return files.map((file) => ({
    file,
    relPath: normalizeRel(file.webkitRelativePath || file.name) || file.name,
  }));
}

async function readAllDirEntries(reader: FsDirReader): Promise<FsEntry[]> {
  const all: FsEntry[] = [];
  for (;;) {
    const batch = await new Promise<FsEntry[]>((resolve) => {
      reader.readEntries(resolve, () => resolve([]));
    });
    if (batch.length === 0) break;
    all.push(...batch);
  }
  return all;
}

async function walkEntry(entry: FsEntry, prefix: string): Promise<UploadEntry[]> {
  const rel = prefix ? `${prefix}/${entry.name}` : entry.name;
  if (entry.isFile) {
    const file = await new Promise<File | null>((resolve) => {
      (entry as FsFileEntry).file(resolve, () => resolve(null));
    });
    return file ? [{ file, relPath: normalizeRel(rel) }] : [];
  }
  if (entry.isDirectory) {
    const children = await readAllDirEntries((entry as FsDirEntry).createReader());
    const nested = await Promise.all(children.map((child) => walkEntry(child, rel)));
    return nested.flat();
  }
  return [];
}

/** 提取拖放文件或文件夹内的全部文件及其相对路径（如 `textures/cover.png`）。 */
export async function entriesFromDataTransfer(dt: DataTransfer | null): Promise<UploadEntry[]> {
  if (!dt) return [];
  const rawItems = Array.from(dt.items);
  const fsRoots: FsEntry[] = [];
  for (const item of rawItems) {
    if (item.kind !== "file") continue;
    const maybe = item.webkitGetAsEntry() as FsEntry | null;
    if (maybe) fsRoots.push(maybe);
  }
  // Synchronously snapshot `dt.files` before any await clears the DataTransfer buffer.
  const fallback = entriesFromFiles(Array.from(dt.files));
  if (fsRoots.length === 0) return fallback;
  const walked = (await Promise.all(fsRoots.map((root) => walkEntry(root, "")))).flat();
  return walked.length > 0 ? walked : fallback;
}
