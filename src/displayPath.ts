/** Format checked drive paths for people. Never pass this back to a file operation. */
export function displayPath(path: string): string {
  const local = path.slice(4);
  return path.startsWith("\\\\?\\") && /^[A-Za-z]:[\\/]/.test(local) ? local : path;
}
