# Voice input

Speak a task instead of typing it, from anywhere on your Mac, and Reverie hands it to an agent. Speech is turned into text on your Mac itself. Your audio never leaves the device.

## Where voice input works

- **Mac with Apple Silicon**: yes. Transcription runs on the Apple Neural Engine.
- **Windows**: no. You can still type tasks into the same popup, which opens with Ctrl-Shift-Space by default.
- **iPhone, iPad and Android apps**: no.

Voice input is part of **Dispatch**, a small popup you open with a keyboard shortcut. Each dispatched task starts a new agent session. Voice input does not type into a session that is already running.

## Set up voice input

The first time you open Reverie on a Mac, it downloads and prepares the speech model in the background. This is a one-time download of about 460 MB. You can type tasks while it finishes.

To check progress, open **Settings > General** and find **Voice input**. When the model is ready, it says **On-device speech is ready.** If setup failed, select **Retry**.

macOS asks for microphone access the first time you record. If you said no, turn it on in **System Settings > Privacy & Security > Microphone**.

To use a specific microphone, choose it under **Microphone** in the **Voice input** section. **System default** follows your Mac's input setting.

## Dictate a task to an agent

1. Press the Dispatch shortcut. By default it is Command-Shift-Space. The popup opens over whatever you are doing and starts listening.
2. Say what you want done, for example "In the website project, find our primary color palette and list where it is used."
3. Press the shortcut again, or select the button at the end of the text field, to stop recording. Reverie transcribes what you said.
4. Read the text and fix anything it misheard. You can type into the field like any text box.
5. Check where the task will go. Reverie suggests a project and topic, or **General** for one-off tasks. Select the destination to change it.
6. Select the agent badge if you want a different agent.
7. Press Return or select **Send to agent**.

Reverie creates the session and starts the agent there. It appears in its topic and on Home, like any other session.

To cancel, press Escape or click outside the popup. Any recording in progress stops.

## Change how Dispatch opens

Open **Settings > General** and find **Dispatch**:

- **Global shortcut** sets the key combination that opens the popup. Select it, then press a new combination. On a Mac you can also tap a single modifier key, such as right Control. This needs the macOS **Input Monitoring** permission. If Reverie asks, select **Open System Settings**, allow Reverie, then relaunch it.
- **Start voice capture on open** begins recording as soon as the popup opens. Turn it off to open the popup ready for typing, with the microphone one click away.

## If voice input is not working

- **The microphone button is dimmed**: the speech model may still be setting up. Check **Settings > General > Voice input**.
- **Microphone access is off**: allow Reverie in **System Settings > Privacy & Security > Microphone**.
- **Speech setup failed**: select **Retry** under **Voice input**. You can still type tasks in the meantime.

## Related pages

- [Run your first agents](first-session.md)
- [Install Reverie](install.md)
