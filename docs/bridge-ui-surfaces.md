# Bridge UI Surfaces

A bridge UI surface is a card, banner or dialog that a program on the computer shows in the mobile app. The program sends it to the bridge over `/rpc`, and the app draws it from a few safe building blocks. The bridge makes no surfaces of its own from what the agents do.

Do not send HTML, JavaScript or names of React components.

## Notifications

The bridge broadcasts surfaces over the existing JSON-RPC notification stream:

- `bridge/ui.present`: show a new surface.
- `bridge/ui.update`: replace an existing surface with the same `id`.
- `bridge/ui.dismiss`: remove a surface.
- `bridge/ui.resolved`: emitted after mobile resolves an action.

Notifications are replayable through `bridge/events/replay` like other bridge notifications.

## Bridge RPC Methods

The bridge also exposes RPC helpers. A program on the computer calls them:

- `bridge/ui/present`
- `bridge/ui/update`
- `bridge/ui/dismiss`
- `bridge/ui/resolve`

`bridge/ui/present` and `bridge/ui/update` accept a full `BridgeUiSurface`. `bridge/ui/dismiss` accepts `{ "id": "...", "threadId": "..." }`. `bridge/ui/resolve` accepts `{ "id": "...", "threadId": "...", "turnId": "...", "actionId": "..." }`.

## Surface Schema

```ts
type BridgeUiSurface = {
  id: string;
  threadId: string;
  turnId?: string | null;
  kind?: string | null;
  presentation: 'workflowCard' | 'modal' | 'banner';
  tone?: 'neutral' | 'info' | 'success' | 'warning' | 'error';
  title: string;
  subtitle?: string | null;
  bodyMarkdown?: string | null;
  blocks?: BridgeUiBlock[];
  actions?: BridgeUiAction[];
  dismissible?: boolean;
  createdAt?: string | null;
  updatedAt?: string | null;
};
```

Supported block primitives:

```ts
type BridgeUiBlock =
  | { type: 'text'; text: string }
  | { type: 'markdown'; markdown: string }
  | {
      type: 'checklist';
      items: Array<{
        label: string;
        status?: 'pending' | 'inProgress' | 'completed';
        detail?: string;
      }>;
    }
  | {
      type: 'keyValue';
      items: Array<{ label: string; value: string }>;
    }
  | { type: 'code'; text: string; language?: string | null }
  | {
      type: 'progress';
      label: string;
      value: number;
      max: number;
      detail?: string | null;
    };
```

Supported actions:

```ts
type BridgeUiAction = {
  id: string;
  label: string;
  style?: 'primary' | 'secondary' | 'destructive';
  dismissesSurface?: boolean;
};
```

## Presentation Guidance

- Use `workflowCard` for turn-scoped details that should sit near the existing plan card.
- Use `modal` for blocking or user-decision details.
- Use `banner` for compact warnings or status updates near the composer.
- Keep `title` short and user-facing.
- Keep `kind` stable for semantic grouping, for example `goal` or `quota`.

## Try It

Open a chat in the mobile app and run:

```bash
npm run bridge:ui:demo
```

That sends a sample `goal` workflow card to the latest chat. Use `npm run bridge:ui:demo -- --modal` or `npm run bridge:ui:demo -- --banner` to test the other presentations. Use `npm run bridge:ui:demo -- --thread <thread-id>` when the latest chat is not the one visible on the phone.

## Rules

- Do not add new block types unless the existing ones cannot represent the workflow.
- Keep action ids stable because mobile sends them back through `bridge/ui/resolve`.
- Include `threadId`; the mobile app scopes surfaces to the active chat.
- Include `turnId` when the surface belongs to a specific turn.
