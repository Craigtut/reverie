# Voice input

Dictate a reply in a running session or start a new task with Dispatch. Reverie transcribes speech on the device you speak into. When you control a paired computer, only the finished text goes to its terminal. Audio and the live preview stay on your device.

## Dictate into a running session

1. Open the session and check that the agent’s prompt has focus.
2. Select the microphone in the bottom-right corner. Allow microphone access the first time you record. If setup is still running, wait for **Start dictation** and select it.
3. Speak and watch the preview. It can change as you speak. Select Stop to paste the finished text into the terminal. On desktop you can also hold the microphone while speaking and release it to finish.
4. Review the text, make any corrections and press Enter to send. On a phone or tablet, tap Enter on the key bar to send with the keyboard closed.

Press Escape or select **Cancel dictation** to discard the recording. Stop before two minutes or Reverie discards it. Switching sessions or losing control of a paired terminal also cancels dictation.

### Keyboard shortcuts

Press the shortcut once to start and again to insert the text. On phones and tablets, use a hardware keyboard.

- Mac, iPhone and iPad use Command+Shift+M.
- Windows and Android use Ctrl+Shift+M.

You can turn off **Show microphone in sessions** in voice settings and still use the shortcut.

## Set up voice input

Open **Settings > General > Voice input** on desktop or **Settings > Voice input** on a phone or tablet. You can do this before pairing.

Reverie downloads Cohere Transcribe 2 Nano on each device. Even if you used voice in an earlier version, you’ll need the new model. After setup, transcription works offline.

- Apple silicon Macs with macOS 14 or later and iPhones and iPads with iOS or iPadOS 17 or later need a 455 MB download.
- Windows x64 and Android arm64 devices need a 528 MB download.

By default, the download starts on an unmetered connection. Choose **Download now** to use your current connection. **Cancel download** also turns off **Download automatically**. If setup fails, select **Retry setup** to resume.

Choose **Test dictation**, say a sentence and select **Stop and preview** to check the result without sending anything to a session. On desktop, choose a **Microphone** or leave it on **System default**. If you denied access, allow Reverie to use the microphone in your device’s privacy settings.

## Start a new session with Dispatch

1. On desktop, press Command+Shift+Space on Mac or Ctrl+Shift+Space on Windows. If the popup opens ready for typing, select the microphone.
2. Say what you want done, for example "In the website project, find our primary color palette and list where it is used."
3. Press the shortcut again, or select the button at the end of the text field, to stop recording. Reverie transcribes what you said.
4. Read the text and fix anything it misheard. You can type into the field like any text box.
5. Check where the task will go. Reverie suggests a project and topic, or **General** for one-off tasks. Select the destination to change it.
6. Select the agent badge if you want a different agent.
7. Press Return or select **Send to agent**.

Reverie creates the session and starts the agent there. It appears in its topic and on Home, like any other session.

To cancel, press Escape or click outside the popup. Any recording in progress stops.

## Change how Dispatch opens

Open **Settings > General > Dispatch**.

- **Global shortcut** sets the key combination that opens the popup. Select it, then press a new combination. On a Mac you can also tap a single modifier key, such as right Control. This needs the macOS **Input Monitoring** permission. If Reverie asks, select **Open System Settings**, allow Reverie, then relaunch it.
- **Start voice capture on open** begins recording as soon as the popup opens. Turn it off to open the popup ready for typing, with the microphone one click away.

## Related pages

- [Run your first agents](first-session.md)
- [Install Reverie](install.md)
