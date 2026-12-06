export type UpdateResult =
  | { kind: "current"; version: string }
  | { kind: "available"; version: string; tag: string }
  | { kind: "unsupported"; version: string };

const latestRelease = "https://api.github.com/repos/khayalsan/wanderer/releases/latest";
const versionPattern = /^v?(0|[1-9]\d{0,9})\.(0|[1-9]\d{0,9})\.(0|[1-9]\d{0,9})$/;

function parseVersion(value: string): [number, number, number] | null {
  if (value.length > 32) return null;
  const match = versionPattern.exec(value);
  if (!match) return null;
  const parts = match.slice(1).map(Number);
  return parts.every(Number.isSafeInteger) ? parts as [number, number, number] : null;
}

function newerThan(candidate: [number, number, number], installed: [number, number, number]): boolean {
  for (let index = 0; index < 3; index++) {
    if (candidate[index] !== installed[index]) return candidate[index] > installed[index];
  }
  return false;
}

// A check only reads release metadata. Installing is always left to the user.
export async function checkForUpdate(installedVersion: string, signal: AbortSignal): Promise<UpdateResult> {
  const installed = parseVersion(installedVersion);
  if (!installed) return { kind: "unsupported", version: installedVersion };

  const response = await fetch(latestRelease, {
    headers: { Accept: "application/vnd.github+json" },
    cache: "no-store",
    credentials: "omit",
    redirect: "error",
    signal,
  });
  if (!response.ok) throw new Error("Couldn’t check GitHub Releases. Try again later.");
  const reader = response.body?.getReader();
  if (!reader) throw new Error("GitHub returned an unexpected response.");
  const chunks: Uint8Array[] = [];
  let size = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.byteLength;
      if (size > 128_000) throw new Error("GitHub returned an unexpected response.");
      chunks.push(value);
    }
  } catch (error) {
    void reader.cancel().catch(() => {});
    throw error;
  } finally { reader.releaseLock(); }
  const bytes = new Uint8Array(size);
  let offset = 0;
  for (const chunk of chunks) { bytes.set(chunk, offset); offset += chunk.byteLength; }
  let release: unknown;
  try { release = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes)); }
  catch { throw new Error("GitHub returned an unexpected response."); }
  if (!release || typeof release !== "object") throw new Error("GitHub returned an unexpected response.");
  const data = release as Record<string, unknown>;
  if (data.draft !== false || data.prerelease !== false || typeof data.tag_name !== "string") throw new Error("No stable release was found.");
  const latest = parseVersion(data.tag_name);
  if (!latest) throw new Error("GitHub returned an unexpected version.");
  return newerThan(latest, installed)
    ? { kind: "available", version: latest.join("."), tag: data.tag_name }
    : { kind: "current", version: installedVersion };
}
