# Releasing Talaria

Installed copies look for a new version 15 seconds after they start and then every 6 hours. They
download it in the background, check its signature, and install it when Talaria is closed. A file
with a missing, wrong or relabelled signature is never installed.

Until the two values in step 3 are set, a build does not look for updates at all.

## Set up once

### 1. Create the signing key

Run this yourself, and choose a strong password when it asks:

```
bunx tauri signer generate -w "$HOME/.tauri/talaria.key"
```

It writes two files outside the repository:

- `talaria.key`: the **private key**. Whoever has it and its password can install software on every
  PC that runs Talaria. Never commit it, send it or paste it into a chat. `.gitignore` blocks `*.key`
  as a second line of defence.
- `talaria.key.pub`: the public key. It is not secret.

### 2. Back it up

**A lost key cannot be replaced.** Installed copies trust only this key, so without it they never
update again and everyone has to install a new version by hand.

- Save `talaria.key` as a file attachment in a password manager, and its password as an entry there.
- Keep a second copy offline, such as on an encrypted USB drive, in another place.
- Test the backup: restore it to an empty folder and sign any file with it:
  `bunx tauri signer sign -f <restored key> <any file>`

If the key may have been seen by someone else: remove the secrets from GitHub, create a new key, and
release a version **signed with the old key** that contains the new public key. Sign with the new key
from the version after that. Copies that skip that one version have to be installed by hand.

### 3. Fill in the address and the public key

In `src-tauri/tauri.conf.json`, under `plugins.updater`:

```json
"endpoints": ["https://github.com/OWNER/REPO/releases/latest/download/latest.json"],
"pubkey": "the contents of talaria.key.pub"
```

The repository has to be public, because Talaria downloads updates without signing in. If the code
should stay private, use a second, public repository for the releases only and put its name here.

### 4. Give GitHub the key

In the repository under **Settings > Secrets and variables > Actions**, add two secrets:

- `TAURI_SIGNING_PRIVATE_KEY`: the contents of `talaria.key`
- `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: its password

Only the release workflow uses them, and only for version tags. Limit who can push tags that start
with `v` (**Settings > Rules > Rulesets**), because pushing one is enough to sign a build.

## Release a version

1. Raise `version` in `package.json`. The app and the installer take it from there.
2. Add a section `## <version>` to `CHANGELOG.md`. It is what people read before they update.
3. Commit, then tag and push: `git tag v<version>` and `git push origin main v<version>`.
4. The workflow **Release** tests, builds and signs, and creates a **draft** release.
5. Download the installer from the draft and try it. Then press **Publish release**. From that moment
   installed copies find it.

To withdraw a version, publish a newer one. Talaria never goes back to an older version.

## Build an installer on this PC

- `bun run tauri build` makes an installer without an update signature.
- With both environment variables from step 4 set (the first can also hold the path of the key), add
  `--config src-tauri/tauri.release.conf.json` to sign it like a release.

The result is in `src-tauri/target/release/bundle/nsis`.

## Windows SmartScreen

The signing key above proves to Talaria that an update is genuine. Windows does not know it. Without a
code-signing certificate from a certificate authority, Windows may show "Windows protected your PC"
when someone runs the downloaded installer. With a certificate, set
`bundle.windows.certificateThumbprint` or `bundle.windows.signCommand` in `tauri.conf.json`.
