# CryoxideMC friends service

A small Cloudflare Worker that lets CryoxideMC players:

- add each other as friends by Minecraft name, with requests to accept or
  decline
- see which friends are online and what they're doing: on the menu, in a
  singleplayer world, or on a server (and which one, if they share it)
- join the server a friend is on, with one tap
- invite friends to the server they're on

Players sign in with the Minecraft account they already use in the app.
The app sends its Minecraft token once. The service checks it with Mojang
and gives back its own session token, which lasts a day. Friend lists are
stored. Online status and invites are kept in memory only.

It runs on Cloudflare's free plan, using a Worker plus one SQLite-backed
Durable Object. Each player online sends one request a minute, so the free
plan's 100,000 requests a day covers about 60 people playing all day, or
many more playing now and then.

## Put it online (no installing anything)

Everything happens in a web browser, through GitHub Actions.

1. **Make a Cloudflare account** at dash.cloudflare.com (free).
2. **Find your account ID:** in the dashboard, open Workers & Pages. The
   Account ID is in the right-hand column. Copy it.
3. **Make an API token:** go to My Profile › API Tokens › Create Token, and
   use the **Edit Cloudflare Workers** template. Create it and copy the
   token (it's only shown once).
4. **Make up a session secret:** a long random string, at least 32
   characters. A password manager's generator works well. It signs players'
   sessions, so keep it private.
5. **Add three secrets to the GitHub repo:** Settings › Secrets and
   variables › Actions › New repository secret.
   - `CLOUDFLARE_ACCOUNT_ID`: the account ID from step 2
   - `CLOUDFLARE_API_TOKEN`: the token from step 3
   - `FRIENDS_SESSION_SECRET`: the secret from step 4
6. **Deploy:** open the repo's Actions tab, pick **Deploy friends service**
   and press **Run workflow**. When it finishes, its log shows the address,
   like `https://cryoxidemc-friends.<your-name>.workers.dev`.
7. **Point the app at it:** put that address in
   `app/Sources/Config.swift`:

   ```swift
   static let friendsServiceURL = "https://cryoxidemc-friends.<your-name>.workers.dev"
   ```

   Commit, and the next build has the CryoxideMC friends list. While this is
   empty, the app shows only Xbox friends.

To check it's up, open the address in a browser. It should say
`{"service":"cryoxidemc-friends","ok":true}`.

## From a computer (optional)

With Node.js installed: run `npm install` here, then `npx wrangler login`,
then `npx wrangler secret put SESSION_SECRET`, then `npx wrangler deploy`.

## What it can see

- Your Minecraft name and UUID.
- Your friends list.
- Whether you're on the menu, in singleplayer or on a server. It only
  sees the server's address if you leave "Let friends join my server" on in
  the app's settings. Addresses on your home network are never shared.

It never sees your Microsoft password or keeps your Minecraft token: the
token is only passed to Mojang to find out who you are.

## API (all POST, JSON, `Authorization: Bearer …`)

| Path | Body | Does |
|---|---|---|
| `/login` | (Minecraft token as the bearer) | → `{session, uuid, name}` |
| `/presence` | `{status: "menu"/"server"/"singleplayer", server, share}` | heartbeat; → state |
| `/state` | | → `{friends, requests, invites}` |
| `/friends/request` | `{name}` | ask someone (or accept, if they asked you) |
| `/friends/accept`, `/friends/decline`, `/friends/remove` | `{uuid}` | |
| `/invite` | `{uuid, server}` | invite a friend to a server |
| `/invites/clear` | `{id}` (or nothing for all) | |
