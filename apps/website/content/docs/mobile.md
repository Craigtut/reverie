# Mobile apps

The Reverie apps for iPhone, iPad and Android let you check on your agents and answer them away from your desk. They show and control the sessions on your paired computers. They do not run agents. Your agents keep running on your computers.

## What you can do from a phone or tablet

- See every paired computer's sessions on **Home**, sorted by what needs you.
- Select **Approve** or **Deny** on a card when an agent asks permission.
- Browse **Recent** and **Projects**, and start new topics and sessions on a computer.
- Open a live terminal and type into it. Tap the agent's prompt box or the keyboard button to bring up the keyboard. A key bar under the terminal gives you Escape, Tab, Ctrl, Enter and the arrow keys.
- [Dictate a prompt](voice.md) with the keyboard closed. Tap the microphone, speak, then tap Stop. Review the text and tap Enter on the key bar to send. On Android, scrolling and using the key bar leave a dismissed keyboard closed.
- Copy text from a terminal. Hold a word to select it, drag the handles to adjust, then select **Copy**.
- Tap a web address in a terminal to open it on your device. Hold it instead for **Open** and **Copy link**.
- On a phone, swipe left on a session for **Done** or **Archive**, or press and hold for the full session menu.

On an iPad in landscape you get the desktop layout with a sidebar. In portrait the sidebar slides over as a sheet.

## Get the app

There is no App Store or Google Play download yet. TestFlight and store releases are coming. For now, you build the app from the source code and install it on your own device.

The app must run the same Reverie version as your computers. Check your desktop version in **Settings > General**, under **Software update**, and build the matching release tag, such as `v0.10.0`. Use a release build, not a development build. Development builds only pair with development copies of the desktop app.

### The easy way: ask your coding agent

If you use Claude Code, Codex or another coding agent, let it do the setup. Open it on a Mac, connect your phone with a cable, and give it a prompt like one of these, with your version.

For an iPhone or iPad:

> Clone https://github.com/Craigtut/reverie and check out the tag v0.10.0. Follow docs/technical/mobile-apps.md to set up what this Mac needs for the iOS app, then make a release build and install it on my iPhone, which is connected by cable. Use my Apple development team from Xcode and keep my team ID out of shared files. Ask me before installing anything system-wide, and tell me each step I need to do on the phone.

For an Android phone:

> Clone https://github.com/Craigtut/reverie and check out the tag v0.10.0. Follow docs/technical/mobile-apps.md to set up the Android toolchain on this Mac, then build the release APK with `npm run mobile:android:build`. The APK is unsigned, so create a signing key stored outside the repository, sign the APK and install it on my Android phone, which is connected by cable with USB debugging on. Ask me before installing anything system-wide.

### Build it yourself

These steps assume a Mac. You need [Rust](https://rustup.rs/), [Node.js](https://nodejs.org/) and the Xcode Command Line Tools, plus the platform tools below.

For Android:

- CMake and the C++ compiler from the Android NDK.
- JDK 17 or newer, for example `brew install openjdk@17`.
- The Android SDK, with `sdkmanager "platforms;android-36" "platforms;android-37.0" "build-tools;36.0.0" "ndk;28.2.13676358"`.
- The Rust target: `rustup target add aarch64-linux-android`.
- An arm64 phone running Android 8.0 (API 26) or later.

For iPhone and iPad:

- Xcode with Swift 6.2 or later, signed in with your Apple account.
- The Rust targets: `rustup target add aarch64-apple-ios aarch64-apple-ios-sim`.
- Developer Mode turned on for a physical device.
- Your development team set in `APPLE_DEVELOPMENT_TEAM`, or in `apps/mobile/src-tauri/tauri.ios.conf.json` as `{"bundle":{"iOS":{"developmentTeam":"YOUR_TEAM_ID"}}}`.
- iOS or iPadOS 16 or later. Voice input needs version 17 or later.

Then, from the repository folder:

```bash
git checkout v0.10.0      # match your desktop version
npm install
npm run mobile:android:build   # Android release APK (arm64, unsigned)
npm run mobile:ios:build       # iOS release build
```

Sign the Android APK with your own key before you install it. Run `npm run mobile:env` if the Android build cannot find Java or the Android SDK.

## Pair your phone with a computer

Your phone and computer need to be on the same local network or the same Tailscale network.

1. On the computer, open **Settings > Devices**, select **Add a device** and choose **Show an invitation**. A QR code appears.
2. Open Reverie on your phone. It shows **No paired devices**. Select **Scan code** and point the camera at the QR code. You can also copy the invitation text on the computer and select **Paste invitation** on the phone.
3. Your phone shows **Verify the code** with six digits. Check that the computer shows the same number.
4. If they match, select **Codes match, pair devices** on the phone and **Numbers match, pair devices** on the computer. If any digit differs, select **Decline**.

When your phone asks, allow Reverie to use the local network and the camera. To pair another computer later, open **Settings** on the phone and select **Add a device**.

Pair only with computers you trust. A paired phone can read and type into live terminals and start agents. See [Use Reverie on several computers](devices.md) for what pairing allows and how to remove a device.

## When the connection drops

If the computer is asleep or out of reach, the app shows that it is looking for it, connecting or waiting to retry. You can still browse saved project, topic and session names. Live sessions open again once the computer is back. Select **Retry** to try again right away.
