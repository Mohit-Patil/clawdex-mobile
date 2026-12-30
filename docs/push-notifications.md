# Push Notifications

Clawdex can tell you on your phone when a turn ends or when an agent waits for you, also when the app is closed.

## Why the bridge sends them

A phone closes the app's connection soon after you leave the app. The bridge goes on running, so it sends the notification:

```
agent ──▶ bridge ──HTTPS──▶ Expo push service ──▶ Apple or Google ──▶ phone
```

The phone registers its push token with the bridge over the connection that needs the bridge token.

## What leaves your network

A notification passes through Expo and through Apple or Google. It holds text of your chat. What the mobile app gets:

| When | Title | Text | Switch in the app |
|---|---|---|---|
| An approval waits | Approval needed | The names of the agent and the folder | Approval needed |
| A plan waits for review | Plan ready | The names of the agent and the folder | Approval needed |
| The agent asks something | Question from the agent | The question, at most 140 characters | Approval needed |
| A turn ends | Turn finished | The last line of the answer, at most 140 characters | Turn finished |
| A turn fails | Turn failed | The error message | Turn finished |

The ids of the chat and of the approval are in it too, so that a tap opens the right place. There is no notification for a turn that you stopped, or while more messages wait in the queue.

Clients of `/v2/rpc` get up to 180 characters, and for an approval also what it is about, such as the command. The title then has the names of the folder and of the computer. A client can register with `detail: "minimal"`: then commands, questions, answers and errors stay out. The details are in [bridge-protocol.md](bridge-protocol.md), section 16.

If you do not want this, turn notifications off in the app under `Settings > Notifications`.

## On the computer

- The devices are stored in `push.json` in the state folder of the bridge, `~/.clawdex/bridge-<port>/`. Version 5 kept them in `.clawdex-push-registry.json` in the work folder. Version 6 does not read that file, because it can come with a project: each phone registers again when its app connects. The old file stays, for the case that you go back.
- The bridge removes a device when the push service says that the app is gone.
- If the push service is slow or down, only the notifications are missing.
- `EXPO_ACCESS_TOKEN` in the environment of the bridge is sent to Expo. You need it only if your Expo project demands it.

## In the mobile app

- After the first connection the app asks for permission once and registers itself. It does so again at each connection, because tokens change.
- `Settings > Notifications` has a main switch and one switch for each kind.
- While the app is open, no banner is shown.
- A notification for an approval has the buttons Approve and Deny. They open the app, which then sends the answer.

The code is in `apps/mobile/src/pushController.ts`, and in `services/rust-bridge/src/services/push.rs` for the bridge.

## Build requirements

Expo Go brings its own push credentials. Your own builds need them in EAS:

- iOS: an APNs key (`eas credentials`, or let EAS manage it)
- Android: a service account key for FCM v1, uploaded to your Expo project

Simulators and emulators get no push tokens. Test on a real phone.
