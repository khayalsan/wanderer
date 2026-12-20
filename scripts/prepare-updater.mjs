// Local release helper. Never reads or writes the update signing private key.
import { readFileSync, writeFileSync } from "node:fs";
import { basename } from "node:path";

const repository = "https://github.com/khayalsan/wanderer";
const version = JSON.parse(readFileSync(new URL("../package.json", import.meta.url), "utf8")).version;

function writeJson(path, data) {
  writeFileSync(path, JSON.stringify(data, null, 2) + "\n", { flag: "wx" });
}

function previewUrl(value, directory = false) {
  const url = new URL(value);
  if (url.protocol !== "https:" || url.username || url.password || url.search || url.hash
      || (url.origin === "https://github.com" && url.pathname.toLowerCase().startsWith("/khayalsan/wanderer/"))) {
    throw new Error("Use a separate HTTPS preview host or repository path without credentials, query or fragment.");
  }
  if (directory && !url.pathname.endsWith("/")) url.pathname += "/";
  return url;
}

const [mode, ...args] = process.argv.slice(2);
if ((mode === "config" && args.length === 2) || (mode === "preview-config" && args.length === 3)) {
  const [publicKeyPath, output, feed] = args;
  const endpoint = mode === "preview-config" ? previewUrl(feed).href : `${repository}/releases/latest/download/latest.json`;
  const pubkey = readFileSync(publicKeyPath, "utf8").trim();
  // Tauri's .key.pub is a base64-encoded minisign public-key file.
  const decoded = Buffer.from(pubkey, "base64").toString("utf8");
  if (!/^[A-Za-z0-9+/]+={0,2}$/.test(pubkey) || !/^untrusted comment: [^\r\n]+\r?\n[A-Za-z0-9+/]+={0,2}\r?\n?$/.test(decoded)) {
    throw new Error("Use the Tauri signer’s .key.pub file, not the private key.");
  }
  writeJson(output, {
    bundle: { createUpdaterArtifacts: true },
    plugins: { updater: {
      pubkey,
      requireSignedVersion: true,
      endpoints: [endpoint],
      windows: { installMode: "passive" },
    } },
  });
} else if ((mode === "manifest" && args.length === 3) || (mode === "preview-manifest" && args.length === 4)) {
  const [windowsSignature, linuxSignature, output, previewDirectory] = args;
  const artifactDirectory = mode === "preview-manifest" ? previewUrl(previewDirectory, true).href
    : `${repository}/releases/download/v${version}/`;
  if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error("Only stable release versions are supported.");
  const windowsAsset = `Wanderer_${version}_x64-setup.exe`;
  const linuxAsset = `Wanderer_${version}_amd64.AppImage`;
  const entry = (path, asset) => {
    if (basename(path) !== `${asset}.sig`) throw new Error(`Expected ${asset}.sig`);
    const signature = readFileSync(path, "utf8").trim();
    if (!/^[A-Za-z0-9+/]+={0,2}$/.test(signature)) throw new Error(`Invalid Tauri signature file for ${asset}`);
    const trustedComment = Buffer.from(signature, "base64").toString("utf8").split(/\r?\n/)
      .find(line => line.startsWith("trusted comment: "));
    if (!trustedComment?.split("\t").includes(`version:${version}`)) {
      throw new Error(`Expected a Tauri signature for version ${version}: ${asset}`);
    }
    return { signature, url: new URL(asset, artifactDirectory).href };
  };
  writeJson(output, {
    version,
    platforms: {
      "windows-x86_64": entry(windowsSignature, windowsAsset),
      "linux-x86_64": entry(linuxSignature, linuxAsset),
    },
  });
} else {
  throw new Error([
    "Use: prepare-updater.mjs config <key.pub> <config.json>",
    "  or: prepare-updater.mjs manifest <windows.sig> <linux.sig> <latest.json>",
    "  or: prepare-updater.mjs preview-config <test-key.pub> <config.json> <HTTPS-feed-URL>",
    "  or: prepare-updater.mjs preview-manifest <windows.sig> <linux.sig> <latest.json> <HTTPS-artifact-directory>",
  ].join("\n"));
}
