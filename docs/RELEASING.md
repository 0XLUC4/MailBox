# Packaging and publishing Mailbox

[Back to the README](../README.md)

## Test a package

Use the [release workflow](../.github/workflows/release.yml) from **Actions > release > Run workflow** to build packages as artifacts without publishing a release. The workflow lists the packages needed to build on Ubuntu.

For a local Windows build, run these commands from the repository root in PowerShell.

```powershell
cargo build --release -p mailbox
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
```

The script writes the portable executable and update manifest to `dist`. The [macOS script](../scripts/package-macos.sh) and [Linux script](../scripts/package-linux.sh) run on their respective platforms.

## Publish a version

Update `version` in the workspace package section of [Cargo.toml](../Cargo.toml). Run the tests and commit the updated manifest and lockfile. Replace `X.Y.Z` with that version and write the release notes in the annotated tag.

```sh
git tag -a vX.Y.Z -m "What changed"
git push origin vX.Y.Z
```

Pushing the tag triggers publication. The final job publishes all packages and `latest.json` together. Check that the release includes each of the following files.

| Manifest platform | First installation | Automatic update |
| :--- | :--- | :--- |
| `windows-x86_64` | `Mailbox-X.Y.Z-windows-x64.exe` | Same executable |
| `darwin-aarch64` | `Mailbox-X.Y.Z-macos-arm64.dmg` | `Mailbox-X.Y.Z-macos-arm64.app.tar.gz` |
| `linux-x86_64` | `Mailbox-X.Y.Z-linux-x64.tar.gz` | Same archive |

The macOS build uses the signing identity from the `MACOS_CERT_P12` and `MACOS_CERT_PASSWORD` secrets when available. Otherwise, the script uses ad hoc signing. Keeping the same identity across releases helps preserve Keychain permissions. The build is not notarized.

## Verify the update

Check the [published manifest](https://github.com/0XLUC4/MailBox/releases/latest/download/latest.json) for the version, release notes, download URLs, byte counts and SHA-256 checksums. Test with an installed copy in a writable folder. Builds inside Cargo's target directory skip automatic installation.

The startup check has a three-second deadline. A download that starts within that window can continue until installation completes. Mailbox checks the package size and checksum before replacing the application. After restart, check the installed version in **Settings > About**.
