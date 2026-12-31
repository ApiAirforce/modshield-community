# ModShield

ModShield is a moderation bot for Discord, Telegram and Slack. The Rust service
handles moderation events and stores configuration in an embedded database.
A web dashboard lets moderators manage their communities.

[MIT license](LICENSE) · [Hosted dashboard](https://app.modshield.xyz) · [Integration guide](docs/integrations.md)

## Run a Discord instance

Use a separate Discord application and a test server you administer. Enable
**Server Members Intent** and **Message Content Intent** in the Discord Developer
Portal. Invite the app with bot and application command scopes. Grant only the
permissions needed by the features you enable.

Install a current stable Rust toolchain, a C compiler, pkg-config, OpenSSL
development headers and CMake. From the repository root, run the tests and
create your configuration.

```sh
cargo test --workspace --locked
cp config.example.toml config.toml
```

Set `guild_id` to your test server ID. Leave `owner_ids` empty unless you
want to grant additional people administrative rights. Provide the bot token
in the process environment as `DISCORD_TOKEN`. For a local Bash session you
can enter it without putting it into shell history.

```bash
read -rsp 'Discord bot token: ' DISCORD_TOKEN
echo
export DISCORD_TOKEN
cargo run --locked --bin airforce-modbot
```

Keep `config.toml`, credentials, local databases and backups private.
The bot stores runtime settings in `modbot.redb` by default. Configure individual
features with the bot commands or the dashboard. Telegram, Slack, billing and AI
integrations are optional. Set up your own accounts for the services you enable.
The Free and Premium plans apply to the hosted service.

## Web interfaces

The classic dashboard is included in the Rust binary. To enable it, configure
the commented dashboard section in `config.toml`. Use a loopback address while
developing. Set the external base URL and configure HTTPS and authentication
before sharing a deployment.

Use Node.js 24 and npm for the dashboard and the website. Both use Astro and Svelte 5.

```sh
(cd dashboard-web && npm ci && npm run build)
(cd site && npm ci && npm run check:i18n && npm run build)
```

Run the bot from the repository root with `DASHBOARD_UI=next` to serve the
static Astro build. Use `DASHBOARD_NEXT_DIR` to override its location. For website
development run `npm run dev` from `site/`. Configure your own URLs, branding,
service terms and privacy disclosures before hosting a website. Values prefixed
with `PUBLIC_` are visible to website visitors.

## Source layout

| Directory | Contents |
| --- | --- |
| `core/` | Platform-independent rules and state transitions |
| `bot/` | Discord gateway, messaging adapters, storage and HTTP dashboard |
| `dashboard-web/` | Astro and Svelte operator interface |
| `site/` | Astro website and user documentation |
| `shared/themes/` | Shared theme presets and generation tools |

## License

Copyright (c) 2024–2026 ModShield / ApiAirforce contributors.

ModShield is released under the [MIT License](LICENSE). Keep the copyright
and permission notices with redistributed copies. Third-party dependencies
retain their respective licenses.

## Ticket routing

See the [Discord ticket guide](docs/ticket-queue.md) to configure the optional Team, User and Owner queues.
