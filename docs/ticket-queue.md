# Ticket queue status — setup

Optional add-on to Tickets. Each open ticket gets a queue status and can be
moved into a category per status. Off by default; existing ticket settings keep
working unchanged.

| Status | Entered when |
|--------|--------------|
| Waiting for Team | Ticket is created, or the opener replies |
| Waiting for User | Ticket staff post a public reply |
| Waiting for Owner | Only via `!ticket status owner` by authorized staff |

Waiting for Owner is sticky: normal messages never leave it. Only authorized
staff can move a ticket out of it with `!ticket status team|user`.

Not counted: bots, webhooks, system messages, members who are neither the
opener nor staff, messages with ignored prefixes (`//` by default),
commands (messages starting with `!`), removed messages and closed tickets
(closed in Discord or in the dashboard). Replies sent while a ticket is moving
are queued and applied in order.
The queue status is separate from claim / close.

## Setup

1. Create one category per status you want to route (any you skip simply
   aren't moved). Give the bot **Manage Channels** there.
2. In the dashboard, open the server settings, select Tickets and
   enable **Route tickets by next reply**. Choose distinct Discord categories
   and the roles allowed to escalate. Save the settings.
3. In the classic editor, use the queue JSON field instead. Enter the object
   inside `queue`. In the full tickets configuration the block looks like this:

```json
"queue": {
  "enabled": true,
  "team_category_id": "<category id>",
  "user_category_id": "<category id>",
  "owner_category_id": "<category id>",
  "staff_role_ids": ["<role id>"],
  "escalation_role_ids": ["<role id>"],
  "move_priority_tickets": false,
  "internal_prefixes": ["//"]
}
```

- **Staff** = `staff_role_ids` + the ticket support role(s) + the server owner.
- **Escalation** (into/out of Waiting for Owner) = `escalation_role_ids` + the
  server owner. Empty list = server owner only.
- Tickets opened under a priority rule with its own category stay in that
  category unless `move_priority_tickets` is `true` (status is still tracked).
- Categories must belong to the same server; otherwise the ticket is not
  moved and status is not changed.
- If the Team category refuses a new ticket (for example, it is full), the
  ticket opens in the normal category instead.

Ignoring a prefix affects routing only. Messages remain visible to the channel.

## Commands (in a ticket channel, staff only)

- `!ticket status` — show the current status
- `!ticket status team|user|owner` — set the status manually. Repeating the
  current status moves the ticket back into that status's category (for
  example, after a category was fixed).

Permissions are checked when the command runs, using the current settings and
roles.

The command still goes through the moderation filters. A message those filters
remove is not handled.

## Notes

- If Discord cannot confirm a move and the bot cannot warn the ticket
  channel, check **Alerts** in the dashboard. Use the channel ID in the
  alert to find the ticket in Discord, then run `!ticket status team`,
  `!ticket status user` or `!ticket status owner` to confirm its queue.
  Check the channel again after outstanding edits have settled. A manual
  move can look identical to a delayed bot edit. A repair can correct the
  current category, but edits without a confirmed response and incidents
  from before tracking began stay flagged while the Discord channel can still be routed. Closing and reopening a dashboard record does not cancel a pending edit.
  Marking an alert as read only acknowledges the notification.
- Ticket warnings require a current team role or a live Discord management
  check. Team viewers can read them. If a check times out, select the
  server in **Alerts** to check it separately. Choose **Older alerts**
  for earlier pages. Bulk acknowledgement applies only in All servers.
- The Alerts inbox and ticket links require the Svelte dashboard. Classic
  has no Alerts inbox. For self-hosted installations, run `npm ci` and
  `npm run build` inside `dashboard-web`, deploy `dashboard-web/dist` in
  the bot's working directory, set `DASHBOARD_UI=next`, and restart the bot.
- Moving a ticket only changes its category. Channel permissions are never
  changed or synced with the category.
- Tickets opened before the queue was enabled are not moved automatically.
  Staff can start tracking one with `!ticket status …`.

## Returning to an older version

Protected ticket warnings have their own table. At every start, the bot moves
any that are still in the regular alert table, in a single transaction. If that
fails, nothing is moved and the bot does not open the database.

The move does not make every older version safe. There is no general downgrade
guarantee.

### Choose the target version

A target is acceptable only if one of these applies:

- It predates ticket warnings. It never writes them and cannot see the separate
  table.
- It writes ticket warnings only to the separate table and checks current
  access before showing them.

These are not acceptable, even after the move:

- A version that writes new ticket warnings to the regular table and shows them
  based on cached permissions, like the first versions with ticket warnings.
- Any later build that still writes them to the regular table, even if it checks
  current access itself. Another rollback could expose those warnings.

To check a target, search its source code for `ticket_category_unconfirmed`. If
there is no match, it predates ticket warnings. If there is one, make sure every
write goes to the separate table. When in doubt, do not use that version.

### Return to it

1. Rehearse all steps on a copy of the database, with the exact target build and
   a separate bot token.
2. Start the current version on the live database and make sure it starts
   successfully. This moves any remaining warnings.
3. Stop the bot and back up its database. Check who can sign in to the dashboard
   and who can read the backup.
4. Start the target version. Make sure **Alerts** shows no ticket warnings to
   accounts without access to them.
5. If anything is wrong, stop it and start the current version again.

Never open a database or backup from before the move with an older version.
Start the current version on it first. Do the same before another rollback if a
version that writes to the regular table has run in the meantime.

Do not copy raw data from the separate table back into the regular one.
