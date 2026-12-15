# Your own server

The project server helps the TV and phone communicate when you pair the devices. Pairing messages are encrypted between them. Builds that include the integration may also use the project server automatically for TMDb features.

## When should you host your own?

For most people, use the configuration that comes with the app. A server of your own is useful if you want to control the deployment, keep the service under your account, or test changes. You need a Cloudflare account and should monitor service limits and costs.

## Quick steps

1. Get a copy of the repository and install Node.js, npm, and Git.
2. Open `apps/relay` and install dependencies with `npm ci`.
3. Sign in to Cloudflare with `npx wrangler login` and choose the Worker name in `wrangler.toml`.
4. Deploy with `npx wrangler deploy` and use the HTTPS address assigned to your deployment. A fictional example is `https://meu-servidor.exemplo.workers.dev`.
5. Open the address in a browser, then test pairing between a TV and phone.

## Point the app to your server

Set the address when building the app. For Tizen, configure `VITE_RELAY_URL`; for Android TV, configure `TARSIO_RELAY_URL`. Use only the HTTPS origin, without a path or trailing slash, for example `https://meu-servidor.exemplo.workers.dev`. Then build and install a new app version.

The complete technical guide, including configuration, deployment, operations, and costs, is in [apps/relay/README.md](../../apps/relay/README.md) and [README.en.md](../../apps/relay/README.en.md). For app setup, also see the [Tizen guide](../../apps/tizen_web/README.md) and [Android TV guide](../../apps/android_tv/README.md).
