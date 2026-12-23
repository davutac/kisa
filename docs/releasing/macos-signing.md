# macOS Code Signing and Notarization

Kisa is signed with a **Developer ID Application** certificate and notarized by Apple. Both are required: Gatekeeper blocks an unsigned app, and installed copies refuse an update that another team signed or that Apple has not notarized.

The release runner is `macos-15`, on Apple silicon.

## One-time setup

### 1. Certificate

Requires an Apple Developer Program membership ($99/yr).

1. In Xcode (Settings → Accounts → Manage Certificates) or on [developer.apple.com](https://developer.apple.com/account/resources/certificates), create a **Developer ID Application** certificate. Do not use "Apple Development" or "Mac App Distribution" — those cannot be notarized for distribution outside the App Store.
2. In Keychain Access, select the certificate _and_ its private key, right-click → Export, and save as `DeveloperID.p12` with a password.
3. Base64-encode it for GitHub:

   ```bash
   base64 -i DeveloperID.p12 | pbcopy
   ```

Certificates expire after five years; the signature on already-notarized builds stays valid past expiry, but new builds need a fresh certificate.

### 2. App-specific password

At [appleid.apple.com](https://appleid.apple.com) → Sign-In and Security → App-Specific Passwords, generate one for notarization. Your Team ID is the 10-character string in the Apple Developer account's Membership Details.

### 3. GitHub secrets

Add these under Settings → Secrets and variables → Actions:

| Secret                        | Value                                   |
| ----------------------------- | --------------------------------------- |
| `APPLE_CSC_LINK`              | base64 of `DeveloperID.p12`             |
| `APPLE_CSC_KEY_PASSWORD`      | password used when exporting the `.p12` |
| `APPLE_ID`                    | Apple ID email                          |
| `APPLE_APP_SPECIFIC_PASSWORD` | app-specific password from step 2       |
| `APPLE_TEAM_ID`               | 10-character Team ID                    |

`MICROSOFT_CLIENT_ID`, for Outlook sign-in, is in the same place. The release fails without the Apple secrets.

## Building signed locally

```bash
APPLE_SIGN_IDENTITY="Developer ID Application" bun run build
```

To notarize as well, store the credentials once, which keeps the app-specific password out of your shell history:

```bash
xcrun notarytool store-credentials kisa-notary --apple-id you@example.com --team-id XXXXXXXXXX
```

```bash
APPLE_NOTARY_PROFILE=kisa-notary APPLE_SIGN_IDENTITY="Developer ID Application" bun run build --notarize
```

Apple's service has to accept the upload and return a ticket, which is then stapled to the app. That takes a few minutes.

## Installing a signed build on this Mac

`scripts/install-mac.sh` builds and signs Kisa and installs it in `/Applications`, never publishing. It refuses to install unless the bundle is signed with a Developer ID Application certificate, has the hardened runtime, and passes `codesign --verify --deep --strict`. If Kisa is running, the script quits it first, waits for it to exit, and reopens it after the install. Only the bundle is replaced; mail data is left alone.

```bash
APPLE_NOTARY_PROFILE=kisa-notary scripts/install-mac.sh --notarize
```

With `--notarize`, the script fails unless the build ends up with a stapled ticket that Gatekeeper accepts. Without it, a build that is signed but not notarized still installs: a locally built app has no quarantine attribute, so Gatekeeper lets it run.

## Verifying an artifact

```bash
codesign --verify --deep --strict --verbose=2 /Applications/Kisa.app
```

```bash
spctl --assess --type execute --verbose /Applications/Kisa.app
```

The second command should print `accepted` and `source=Notarized Developer ID`. On a `.dmg`, `xcrun stapler validate Kisa-mac-arm64.dmg` confirms the notarization ticket was stapled.
