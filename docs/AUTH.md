# Account and sign-in

> The desktop app is standalone and has no Classic sign-in
> (`crates/renge-account/src/standalone.rs`). This describes the code behind
> that gate.

Decision taken 2026-11-01 by the person building this app:

> "It should be one login, OAuth can go. Cookies should be the source of truth
> for logged in profile."

This file replaces `LOGIN.md` (folded in below and deleted; its OAuth
sections were dead).

## The decision

- **One credential: the `.RENGESECURITY` cookie session.** It is the only thing
  Renge Engine uses to identify the signed-in person.
- **OAuth 2.0 / PKCE is removed** (round 10): no client id, no localhost
  callback listener, no token endpoint or refresh tokens, no scopes, no
  `OAuthConfig` / `DEFAULT_SCOPES` / `CALLBACK_PATH`, no OAuth panel or
  "test sign-in config". An old `account.toml` with an `[oauth]` table is
  rewritten without it, and old OAuth tokens are deleted from the keyring.
- **The profile is derived from the cookie, not stored independently.**
  Signed in means `users.online.invalid/v1/users/authenticated` answered 200 for
  the cookie this run; anything else is "signed out". The profile (id, name,
  displayName) and `avatar.online.invalid/v1/avatar` are cached for display
  only, in `~/.cache/renge/session.json`, under a one-way key of the
  cookie (SHA-256 with an app prefix), so a cookie change invalidates them.
- The signed-in account also authorizes place saves and publishes.

## Where the cookie lives

- Import source: `~/.config/renge/classic-cookie` (macOS:
  `~/Library/Application Support/renge/classic-cookie`), mode `600`, one line
  (with or without the `.RENGESECURITY=` prefix). Set by hand; never written
  by the app. A file readable by others is refused.
- Runtime copy: the login keyring through the `keyring` crate (Secret
  Service on Linux, Credential Manager on Windows, the login Keychain on
  macOS), service `renge`, user `classic-cookie`. A session an older build stored with `secret-tool`
  (attributes `service Renge Engine key classic-cookie`) is read once, moved into
  the keyring and removed. The app reads the keyring first and imports from
  the file when the keyring has none (once per file value:
  `classic-cookie.imported` holds the one-way key of the value already
  imported). **Sign out** removes the keyring copy and stops the file from
  being imported again until **Try again**.
- `RENGE_COOKIE_FILE=<path>` names another cookie file for one run. That
  run signs in as the file's account and nothing else: the file is never
  imported into the keyring or marked imported, and a missing or empty file
  is an error rather than a fall-back to the keyring's account.
- Saved accounts (switching): service `renge`, user `classic-account-<id>`
  (older builds used `service Renge Engine key classic-account user <id>`, moved
  over the same way), one per account that signed in; switching copies one
  into the active slot after Classic accepts it. `account.toml` keeps only
  id, name, display name.
- Never: the project folder, `account.toml`, any log, any screenshot, any
  `checks/` artifact, any error message. In code the value is a `Cookie`
  whose Debug / Display print `<redacted>`; it only goes into the `Cookie`
  header of requests to `*.online.invalid`. A rejected cookie is reported as
  "signed out (Classic did not accept the saved session: HTTP 401)", never
  echoed. The self-test step "account-session" checks that no Output line or
  result contains it.

## Evidence: what the cookie reaches

Probed 2026-11-01 against the live cookie (account @Owner2, id
10000000003). `200` means the endpoint accepted the session.

| Endpoint | Result | Gives |
|---|---|---|
| `users.online.invalid/v1/users/authenticated` | 200 | `id`, `name`, `displayName` — the profile |
| `avatar.online.invalid/v1/avatar` | 200 | `playerAvatarType`, `scales`, `bodyColors` (BrickColor numbers), worn `assets` |
| `www.online.invalid/my/account/json` | 200 | legacy account fields (id, name, email state) |
| `develop.online.invalid/v1/user/universes?limit=50` | 200 | the experiences this account owns (one: "Owner2's Place", universe 100000004, root place 100000005, private) |
| `develop.online.invalid/v1/universes/{id}` | 200 | universe details |
| `assetdelivery.online.invalid/v2/assetId/{id}` | 200 | asset bytes: public ones anonymously; with the cookie also the account's own private place and assets served only to signed-in accounts (the current dynamic head 123480233606534 and its cage 76523574292282; catalog layered clothing such as 8516620262). The cookie has to be the current generation — see "Cookie rotation" below |
| `apis.online.invalid/...` (Open Cloud) | 404 | **not cookie-authenticated** |
| `data.online.invalid/Data/Upload.ashx` (POST) | 403 + `x-csrf-token`, then 307 → `request-error?code=404` | see "Publishing" |
| `www.online.invalid/ide/publish/UploadExistingAsset` (POST) | 404 | see "Publishing" |

`limit` on `develop.online.invalid/v1/user/universes` only accepts `10, 25, 50,
100` — anything else is a 400. Cloudflare fronts these hosts: requests carry
a browser-like user agent, and redirects are reported rather than followed
(a cookie call sent to a login page is a refusal; a POST must not be
replayed elsewhere).

The account's `playerAvatarType` is **R6**, with non-default scales (height
0.9, width 0.7, head 0.95, depth 0.85), torso BrickColor 26 (Black) and the
rest 1003 (Really black): a real-world test of the R6 rig and, when a place
forces R15, of scale-aware body parts.

## Cookie rotation

Classic rotates `.RENGESECURITY` on a cadence of hours to days and announces
the next value in a `Set-Cookie` reply (`Upcoming .RENGESECURITY Cookie
Format Changes`, DevForum 4328913, 2026-02-03). A client that ignores it
keeps an outdated value. Renge Engine follows it: `Session::validate` keeps the
rotation the identity call hands out, every other reply is checked
(`Session::apply_rotation`), the copies `Session::downloader` makes share the
value, and a rotation is written to the keyring (the active slot, and the
saved-account slot when there is one) so the next start uses it.

Asset delivery enforces the rotation before the other hosts do [verified:
live 2026-11-15, with a signed-in account's cookie that had gone a
rotation stale]. With an outdated value:

- `users.online.invalid/v1/users/authenticated` answers 200 — and hands out the
  next value in `Set-Cookie`;
- `assetdelivery.online.invalid/v2/assetId/{id}` answers **200 with
  `errors[0]` code 401 "Authentication required to access Asset."**
  (`customErrorCode` 11) for private assets, the account's own places
  included. Headers do not change that: `Classic-Place-Id`,
  `Classic-Browser-Asset-Request`, `AssetType` (matching or not),
  `AssetFormat`/`Classic-AssetFormat`, a Studio or browser user agent, HTTP/1.1
  and HTTP/2, and the `rbxas` cookie all answer the same 401; `AssetType`
  mismatch answers 403 code 8 instead.

With the rotated value the same requests serve the bytes (avatar animation
assets 72515517400250 1166 B, 82874913229227 1167 B, 86581706084882 1601 B,
87313977906892 1132 B, 112358977833574 1131 B, 127578931479679 1133 B,
137009629513823 1210 B; one of the account's places, 167 763 B).
`Session::download_asset`
therefore asks the identity endpoint for the rotation once when asset
delivery refuses on authentication, and retries.

## CSRF

A state-changing POST is answered `403` with an `x-csrf-token` header;
Renge Engine repeats the same request with that value in `X-CSRF-TOKEN` and
keeps the token for the session (`Session::post_csrf`), by Studio's own rule
: only for methods other than GET, HEAD,
OPTIONS and TRACE, only when the new token is non-empty and differs from the
one sent, at most 3 times. Studio also treats `.RENGESECURITY`,
`.RBXIDCHECK` and `.RBXID` as secret cookie names; Renge Engine
never shows any of them. Verified on every
self-test run with a POST to `Upload.ashx?assetid=0` (no asset 0 exists, so
nothing can be written).

## Publishing

Tried end to end on 2026-11-01 without changing anything: the account's own
default place (100000005, Classic's 2019 starter template, private, not
updated since 2019) was downloaded and its unchanged bytes uploaded again,
then downloaded once more and compared.

- `POST data.online.invalid/Data/Upload.ashx?assetid=100000005`: the CSRF
  token is accepted, then the endpoint answers `307` to
  `www.online.invalid/request-error?code=404` (also for `assetid=0`, and with
  `&type=Place`). The legacy upload endpoint no longer takes place uploads.
- `POST www.online.invalid/ide/publish/UploadExistingAsset?assetId=…&isAppCreation=true` (the route Studio builds, strings `/ide/publish/UploadExistingAsset` and `assetId=%s&isAppCreation=true`): `404 {"errors":[{"code":0,"message":""}]}` for the account's own place as for asset 0. Studio authenticates that call with its own sign-in, not the web cookie, and Renge Engine doesn't pretend to be Studio.
- After both, the place's bytes were identical to before (367 380 bytes):
  nothing was written.

The editor sends edited place bytes to
`PATCH apis.online.invalid/assets/user-auth/v1/assets/{placeId}` with the signed-in
session and a CSRF token. The multipart request contains the place file and
a `Place` metadata object. Save sends `published: false` and Publish sends
`published: true`. The editor waits for the upload operation to finish before
recording the new place version.

### SurfaceAppearance texture packs

Desktop Save to Classic and Publish prepare the place snapshot in
`crates/renge-core/src/texture_pack/publish.rs`. Studio can preview loose
image maps even when the game client cannot load the material. The snapshot
keeps those maps and adds a `TexturePack` asset reference. Existing packs are
preserved. Changing a map or alpha mode invalidates its pack.

The signed-in session uploads one version 2 XML descriptor per distinct set
of image IDs and alpha mode. The descriptor uses the SurfaceAppearance
layout observed in Studio assets. The editor caches successful IDs by creator
under `texture-packs/` in its asset cache. A failed upload stops the place
submission. Completed packs remain available for a retry. This step runs on
the desktop place upload path. Local file saves and server-side Team Create
publishing use separate paths.

## Code

| Where | What |
|---|---|
| `crates/renge-account/src/session.rs` | `Cookie` (redacted), keyring via `store.rs`, the import file, `Session` (validate, GET, `post_csrf`, avatar, owned universes, asset download, place upload), `ProfileCache` |
| `crates/renge-account/src/api.rs` | `Client::open` (cookie → validated session → cache), experiences, downloads, publishing; `public_asset` stays anonymous |
| `crates/renge-account/src/config.rs` | bookmarks and the signed-out flag only |
| `crates/renge-account/src/store.rs` | system keyring entries used for saved account sessions |
| `src/account_ui.rs` | Account panel (active account, saved accounts, switch, add by pasted cookie, sign out) and the Publish to Classic window |
| `crates/renge-engine/src/avatar.rs` | the avatar from the session's own description |
| `crates/renge-account/src/cloud.rs` | places on Classic: lists, resolve, download, versions, Team Create status, cache, save with the version check |
| `crates/renge-account/src/mock.rs` | a local HTTP stand-in for Classic's hosts (tests) |
| `src/cloud_ui.rs` | File > Open from Classic, Save to Classic / Publish, Experience Settings |
| `crates/renge-core/src/assets.rs` | downloads use the session; background loads fall back to it for login-only assets |

## Places on Classic (round 27)

Probed 2026-11-04 with the session, read-only, first as @testuser2
(10000000004, owns nothing, no groups), then as @testuser1 (10000000001),
who collaborates on a live Place A session (universe 10000000003, place
100000000000004, owner Owner1 100000002, Team Create on) and is a Member of
the group Place B (12989002). No call here changed anything; the
POSTs are "get" calls.

| Endpoint | Result |
|---|---|
| `develop.online.invalid/v1/user/universes?limit=50` | 200, owned experiences (none for either account) |
| `apis.online.invalid/universes/v1/search?creatorType=Team&creatorTargetId=<me>&…&surface=StudioStartPage` | 200; Shared with Me (testuser1: a live Place A session, `isTeamCreateEnabled: true`). Without `creatorTargetId`, or someone else's: 401 "Authenticated user does not match target" |
| `…/universes/v1/search?creatorType=User&creatorTargetId=<me>` | 200 (Studio's Owned tab) |
| `groups.online.invalid/v2/users/{id}/groups/roles` | 200, groups and role names |
| `groups.online.invalid/v1/groups/{id}/membership` | 200, the role's permissions; `groupEconomyPermissions.manageGroupGames` = may edit the group's experiences (false for Member) |
| `apis.online.invalid/creator-home-api/v1/groups?surface=StudioStartPage` | 200, Studio's group menu (all groups, role name, no permissions) |
| `develop.online.invalid/v1/user/groups/canmanage` | 200 (empty for both) |
| `develop.online.invalid/v1/groups/{id}/universes` | 403 "You are not authorized for access." for a role that can't edit |
| `develop.online.invalid/v1/universes/{id}`, `…/multiget?ids=` | 200 for any universe: name, rootPlaceId, creatorType / creatorTargetId / creatorName |
| `develop.online.invalid/v1/universes/{id}/places` | 200 for any universe |
| `apis.online.invalid/universes/v1/places/{placeId}/universe` | 200 `{universeId}`, also for private places; an unknown place gives a null id |
| `games.online.invalid/v1/games/multiget-place-details?placeIds=` | 200 place name, also for private places |
| `develop.online.invalid/v2/places/{id}` | 403 unless the place is editable |
| `assetdelivery.online.invalid/v2/assetId/{placeId}` | 200; the reply header `classic-assetversionnumber` is the newest version. No access: 200 with `errors[0]` 409 "User is not authorized to access Asset."; without the cookie: 401 "Authentication required" for any place |
| `…/v2/assetId/{placeId}/version/{n}` | 200 for any version of a readable place (Baseplate v1, v70) |
| `apis.online.invalid/place-version-history-api/v1/{placeId}/history?pageSize=` | 200 for an editor (a live Place A session: 50 rows, `version` as a string, `saveType` a number, `isPublished`); 403 otherwise |
| `develop.online.invalid/v1/assets/{id}/saved-versions` | 200 for an editor (`assetVersionNumber`, `created`, `isPublished`); 403 "…permissions to manage the asset" otherwise |
| `apis.online.invalid/creation-storage/v1/places/{id}/place-version-log` (in Studio) | 404 |
| `develop.online.invalid/v1/universes/multiget/teamcreate?ids=` | 200; `data[{id,isEnabled}]` only for universes the account can edit (a live Place A session: true), empty otherwise |
| `develop.online.invalid/v1/universes/{id}/teamcreate` | 200 `{isEnabled}` for an editor; 403 otherwise |
| `develop.online.invalid/v1/universes/{id}/permissions` | 200 `{canManage, canCloudEdit}` (a live Place A session true/true, Baseplate false/false) |
| POST `apis.online.invalid/team-create-service/v1/GetCanCollaborate` `{universeId}` | 200 after the CSRF 403: `CanCollaborate`, `Error` ("None", "NotAuthorized"), `HasTenure`, `UserCapabilities` |
| POST `…/collaboration/hasTenure` | 200 `{HasTenure:false}` for Baseplate |
| POST `…/collaboration/join` | 403 "RccForbidden: … does not have edit permission" for Baseplate (not used by Renge Engine) |
| `thumbnails.online.invalid/v1/games/icons?universeIds=…&size=150x150&format=Png` | 200, CDN PNG URLs (fetched without the cookie) |
| `develop.online.invalid/v1/gametemplates` | 200, Classic's templates (Baseplate 28220420 / 95206881, by Templates 998796, uncopylocked) |

The local cloud tests exercise authenticated uploads, version conflicts and
server-reported errors without changing an experience on Classic.

### Seeing your own games

The session is whatever cookie the import file / keyring hold. Renge Engine
lists the experiences of *that* account: owned ones, its groups' (when the
role has "Edit group experiences"), and ones it collaborates on. To see a
main account's games either sign Renge Engine in with that account's cookie, or
keep the alt and add it as a collaborator (Shared with Me; edit permission
for saving) or give its group role "Edit group experiences".

## Team Create (later; the reason any of this exists)

- **Known:** joining is web API — the Team Create status for a universe /
  place gives a session, then a WebSocket realtime connection carries it.
  It runs on the same cookie session.
- **Unknown, and must be captured before any promise:** the binary
  instance-delta protocol, presence, per-instance locking, version
  reconciliation, join / leave / reconnect, and edit permissions.
- **Blocker:** there is no real Studio or client on this machine to
  observe. `~/.local/share/renge/studio` is an offline mock that never talks
  to Classic, so it cannot show a Team Create handshake. A real client has to
  be installed first, then the session captured.
- Renge Engine already has the supporting pieces — the renge DOM (`crates/renge-core/src/doc.rs`)
  and server-to-client replication (`crates/renge-engine/src/replicate.rs`) — so this is
  protocol and session-lifecycle work, not a rewrite.

## Getting a cookie (not automated)

The cookie is put in the import file by hand. An in-app login was looked at
and set aside: a username/password POST to `auth.online.invalid/v2/login` meets
2FA and FunCaptcha challenges that can't be solved programmatically, and
Classic's risk checks flag that request shape. If an in-app login is added
later, it should be a real browser view (WebKitGTK at `online.invalid/login`)
where the person types their own password and answers their own
challenges, with Renge Engine reading `.RENGESECURITY` from that view's cookie
store.

## Sequencing

1. Cookie store + validation + profile cache (the whole of "signed in"). Done.
2. Place-file uploads use the signed-in session through the user-auth Assets API.
3. OAuth removed.

4. Team Create on the same session.

## Open questions

- Cookie lifetime: how long a session survives without a page load, and
  whether `users.online.invalid/v1/users/authenticated` stays a safe liveness
  probe (it has on every run so far).
- Which client version does the Team Create realtime protocol expect?
