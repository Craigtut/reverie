# Use Reverie on several computers

Pair your computers so you can start agents on one and see, answer and control them from any other. A desktop at home and a laptop on the couch, or a Mac and a Windows PC, can share one view of your work. Each computer keeps its own projects and runs its own agents. There is no account, cloud service or shared database involved.

## Before you pair

- **Trust the other computer.** Pairing is one two-way decision with no view-only mode. Anyone using a paired device can see your project and session names and statuses, read and type into live terminals, and start agents that can change files on your computer. This also covers projects you add later. Only pair computers you trust at that level.
- **Use the same Reverie version on both.** Update both computers before you pair, and keep them updated together. A device with a different version shows **Different versions. Update both devices to the same version.**
- **Connect both to the same network.** Both computers need to be on the same local network or on your own Tailscale network.

## Pair two computers

Keep both screens in view while you do this.

1. On both computers, open **Settings > Devices** and select **Add a device**.
2. On the first computer, choose **Show an invitation**. Reverie shows a QR code and the invitation text. Select **Copy**.
3. Get the invitation to the second computer. Treat it as private, since it lets a device ask to pair with yours.
4. On the second computer, choose **Use an invitation**, paste the text into **Invitation**, and select **Use invitation**.
5. Both computers show **Compare both screens** with the other device's name and a six-digit number.
6. If all six digits match on both screens, select **Numbers match, pair devices** on both computers. If either number is missing or different, select **Decline**.

When pairing finishes, the other computer appears under **Paired devices**.

### Allow network access

The first time you pair, your system may ask for permission:

- On a Mac, allow Reverie to use the local network and accept incoming connections from your devices.
- On Windows, if Windows Firewall asks, allow Reverie on a trusted private network. Leave public networks unchecked.

### If pairing does not finish

If you see **Pairing didn't finish**, select **Show a new invitation** and try again. If one computer still lists the other from an earlier attempt, remove that entry on both computers first.

## Work with a paired computer's sessions

Once paired, the other computer's sessions show up next to yours. Home includes sessions from every online computer, and **Projects** groups the sidebar by device. You can:

- **Open** a session to watch its live terminal and type into it.
- **Start** a new session. Select the plus beside a project to create a topic, or beside a topic to start a session, then choose an agent installed on that computer.
- **Resume** a saved session with **Resume session**.
- **Answer requests** with **Approve** or **Deny** on the session's card or banner.
- **Organize** sessions: rename them, choose **Mark for follow-up** or **Done for now**, or find them in search.
- **Stop** an agent. Right-click the session in the sidebar and choose **Stop agent**. Closing a running remote tab asks before it stops and archives the session on its computer.

Agents always run on the computer that owns them. Switching tabs never stops an agent, and quitting Reverie on one computer only stops that computer's own agents.

### Take over a terminal

A running terminal can only be controlled from one place at a time. If another device is using it, choose **Take control** to move the live view to the device in front of you. Reverie resizes the terminal to fit. The agent keeps running on its own computer.

The computer you took it from shows **Another device is using this terminal**. Choose **Take control** there to get it back. On the other device, switching to another tab or closing the window also releases control.

### When a computer is offline

If a paired computer goes to sleep or leaves the network, Reverie keeps its project, topic and session names for up to seven days, so you can still browse them. Live sessions open again once the computer is back online. Reverie reconnects on its own.

If the other computer's address has changed and Reverie cannot find it, use a fresh invitation from that computer to refresh its details.

## Remove a device

1. Open **Settings > Devices**.
2. Select **Remove** next to the device.
3. Confirm with **Remove device**.

The removed device loses access right away, even if it is offline. Agents keep running on both computers. Remove the entry on the other computer too, especially if you plan to pair again.

## Related pages

- [Mobile apps](mobile.md) to view and control your computers from a phone or tablet.
- [Let agents message each other](agent-messaging.md), including agents on paired computers.
