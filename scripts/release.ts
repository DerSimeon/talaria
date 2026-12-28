// Collects what a GitHub release needs into dist-release/: the installer, latest.json (which
// installed copies of Talaria read) and the release notes. Usage: bun scripts/release.ts owner/repo
import { mkdir, rm } from "node:fs/promises";

/** The part of the changelog below "## version". */
export function notes(changelog: string, version: string): string {
  const parts = changelog.split(/^## +/m).slice(1);
  const part = parts.find((p) => p.split(/\r?\n/, 1)[0]!.trim() === version);
  const text = part?.slice(part.indexOf("\n") + 1).trim();
  if (!text) throw new Error(`CHANGELOG.md has no section "## ${version}"`);
  return text;
}

if (import.meta.main) {
  const repo = process.argv[2] ?? "";
  if (!/^[\w.-]+\/[\w.-]+$/.test(repo)) throw new Error("Usage: bun scripts/release.ts owner/repo");
  const { version } = await Bun.file("package.json").json();
  const { plugins } = await Bun.file("src-tauri/tauri.conf.json").json();
  const { endpoints, pubkey } = plugins.updater;
  // Without these, the copies people install now would never find a later version.
  if (!pubkey || !endpoints.length) throw new Error("Set the update address and public key in src-tauri/tauri.conf.json first. See docs/releasing.md.");

  const built = `src-tauri/target/release/bundle/nsis/Talaria_${version}_x64-setup.exe`;
  const file = `Talaria_${version}_x64-setup.exe`;
  const signature = (await Bun.file(built + ".sig").text()).trim();
  const text = notes(await Bun.file("CHANGELOG.md").text(), version);
  const latest = {
    version,
    notes: text,
    pub_date: new Date().toISOString(),
    platforms: { "windows-x86_64": { signature, url: `https://github.com/${repo}/releases/download/v${version}/${file}` } },
  };
  await rm("dist-release", { recursive: true, force: true });
  await mkdir("dist-release");
  await Bun.write(`dist-release/${file}`, Bun.file(built));
  await Bun.write("dist-release/latest.json", JSON.stringify(latest, null, 2));
  await Bun.write("dist-release/notes.md", text);
  console.log(`dist-release/ is ready for v${version}`);
}
