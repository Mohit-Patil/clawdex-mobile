# Releasing the iOS app

The native app lives in `apps/ios`. This page takes it to TestFlight and from there to the App Store. Android and the older iOS app still come from `apps/mobile`, see [eas-builds.md](eas-builds.md).

## Order

The native app speaks a protocol that bridges before 6.0 do not know. So nobody may get the app before the bridge is on npm. The new bridge still serves every older app.

1. TestFlight on your own phone, over the installed app. Go through the checklist below.
2. The privacy page on the website has the text for this version (workflow **Pages**). The app links to it, and Apple reads it.
3. Submit to the App Store with **Manually release this version**. The review bridge has to be a 6.0 bridge.
4. Apple has approved the app: publish the npm package and check that `npm view clawdex-mobile version` shows it. A push to `main` publishes it, so merge only now.
5. Release the app in App Store Connect, as a phased release. Phones below iOS 26 keep the old app.

A later version that needs no newer bridge can skip step 4.

## Send a build to TestFlight

### From your Mac

Sign in to Xcode with your Apple account once (Xcode, Settings, Apple Accounts). The Mac has to run a released macOS and Xcode: Apple may refuse what a beta builds. When it does not, use GitHub. Then:

```bash
apps/ios/Tools/release.sh upload
```

### From GitHub

Run the workflow **iOS release** (Actions, iOS release, Run workflow). For a version that is not on `main` yet, push a tag to its commit instead: `ios-v6.0.0`, and `ios-v6.0.0-2` for a second build. The workflow needs three repository secrets:

| Secret | Where it comes from |
|---|---|
| `ASC_KEY` | App Store Connect, Users and Access, Integrations, Team Keys: create a key with the role **Admin** and paste the whole `.p8` file. Lower roles cannot sign for the store. |
| `ASC_KEY_ID` | the key's id, on the same page |
| `ASC_ISSUER_ID` | the issuer id above the list |

An Admin key can do almost anything in your account. Keep it in GitHub's secrets only, and revoke it when you stop using the workflow.

### What the script does

It builds the release, checks it, signs it with a certificate that Apple keeps (you never handle one), checks the signed file and only then uploads it. It stops when the bundle id is wrong, the privacy manifest is missing, the file is signed for another team, or push is still set to `development`.

Without `upload` it stops after the first checks. That needs no account, takes about a minute, and CI does it for every pull request that changes the app.

The version is `MARKETING_VERSION` in `Clawdex.xcodeproj`. The build number is the time of the build in UTC, for example `20261225.728`, so it is always higher than the last one.

## Checklist on a real phone

Simulators cannot answer these:

- [ ] Installed over the old app: computers, drafts, saved prompts and pins are there.
- [ ] A fresh install asks for the local network, and pairing goes on after "Allow".
- [ ] The camera reads the pairing code.
- [ ] A push arrives with the app closed, and a tap opens the right session.
- [ ] An approval can be answered from the notification.
- [ ] A voice message is written into the message field.
- [ ] Face ID guards "always allow" when it is switched on.
- [ ] After a night in the pocket the app shows the current state within a second or two.
- [ ] A long session scrolls smoothly and stays at the end while text streams.
- [ ] VoiceOver: pair, answer an approval. In a long session scroll up one page with three fingers and step through a few rows; the list must stay where it is.

## App Store

- Review notes: [app-review-notes.md](app-review-notes.md). Apple needs a bridge it can reach over **HTTPS**; the app refuses plain HTTP outside private networks.
- Read [privacy-policy.md](privacy-policy.md) and the answers under App Privacy once more when something changed about what leaves the phone.

## When it fails

| Message | What helps |
|---|---|
| `Cloud signing permission error` | The key or the account has no Admin role. |
| `No Accounts` or `No signing certificate` | Xcode is not signed in, or one of the three secrets is missing. |
| `The bundle version must be higher` | An earlier upload of the same version has a higher build number. Raise `MARKETING_VERSION`. |
| Push arrives in TestFlight but not from Xcode builds | Builds from Xcode use Apple's test service, TestFlight and the store use the real one. |
