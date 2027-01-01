# Palace

A Rust card game for desktop and web for one person against one computer opponent. The default rules follow Swedish Vändtia, not one of the many English-language Palace variants. The desktop game works without a browser, account or network.

When you open Palace or choose **New game**, choose the rules, card count
and opponent before dealing. Only opponents available for the selected
rules and row size appear. **Easy** is the original computer player.
On Standard, **Medium** plays like Easy while the stock lasts. Once it
runs out, Medium uses the built-in Standard network for hand cards and
returns to Easy for open and blind cards. Both Medium and Hard follow a
covered endgame recommendation when available.

On Standard, **Hard** uses the usual opening and a neural network trained
by self-play. It scored 81.2% against Easy in 10,000 games with the Standard
endgame table (draws count half).

On House, **Medium** uses the L13 opening arrangement and the archived
playing policy. **Hard** adds a short search over possible card distributions
in selected positions. **Neural** uses the same opening and a separate
network that scores about 80% against House Hard. These three House
opponents require 3 or 4 cards per row.

Advanced opponents use a compatible endgame table when available and
can play without it. The computer's face-up exchanges and temporary stacks are public, but its
stock draws and unrevealed hand cards stay private. Card counting is a
separate setting. **Cancel** returns to the current game without redealing.

After starting a deal, choose **Finish the game for me** (on a phone, in
the menu), or press **F**. The computer plays your current seat's legal
moves from the same observation as a normal opponent, using Standard Hard
(the embedded neural policy), House Neural for the supported 3- and 4-card
rows, or the strongest compatible fallback if the model is unavailable.
The current policy is named on the Stop button. It uses covered endgame
recommendations when available, never the opponent's hidden hand or stock
order. Your opponent and setup do not change. Cards are marked, played,
revealed and refilled with the usual animations and pauses. Choose **Stop**
or press **F** or **Esc** to take back control; an already played card's
animation may finish, but no pending decision is played. Forced-move
Autoplay is switched off when taking over, so Stop returns to manual play.

## Palace Web

[Play Palace in your browser](https://mtandersson.github.io/palace-game/).
The **Palace Web** workflow builds the static site and checks loading,
reloading and dealing in Chrome under `/palace-game/` on pull requests.
Only successful builds on `main` can publish through the GitHub Pages
environment. Set **Settings → Pages → Source** to **GitHub Actions**.
Web updates are independent of desktop tags and installers.

After deployment, check the environment URL and reload before dealing.
To roll back, revert the offending change through a PR against `main`.
The merged revert publishes automatically. To retry the current version,
run **Palace Web** manually on `main`.

### Play on a phone

Hold the phone upright for a table made for touch. Tap a card to raise it, tap
more cards of the same rank to add them, then press the Play button. You can
also flick the cards up. Tap the pile to see the latest move. With card
counting on it also shows the ranks you have not seen and those that have been
cleared. Tap the stock, the computer's hand or its table cards for the odds that
a mouse shows by hovering. When you may draw blind, the chance to play the card
stands under the stock, and a tap shows the odds before you draw. The menu holds
rules, autoplay, card counting, offline storage and new games.

To install Palace on an iPhone or iPad, open it in Safari and choose **Share**,
then **Add to Home Screen**. It then opens full screen, without browser bars.

### Install and play offline

Open Palace online and wait for **Ready offline**. In browsers that support
installation, choose **Install Palace** in the browser menu. You can also
play in a regular tab. The first successful cache includes both rulesets,
graphics and built-in opponents. To use endgame tables offline, play online
until the relevant table shows **Active**. Without it, play continues with
the built-in opponents.

Palace looks for updates when you open it or return to it. Before your first
tap or key it restarts with the new version by itself. During a game it shows
**New version · Restart to update** and waits for you. With several Palace
windows open, close them all to update. Refreshing or closing a game loses the
current deal.
Clearing site data removes offline files and endgame tables. On browsers
without service worker support, play online.

## Play locally in a browser

From the repository root, run:

```sh
nix develop .#web
./scripts/build-web.sh
python3 -m http.server 8022 --bind 127.0.0.1 --directory target/web
```

Open [Palace](http://127.0.0.1:8022/) in Chromium or Firefox with WebGL enabled.
Without Nix, use the pinned Rust toolchain, `rustup target add wasm32-unknown-unknown`,
Bash and Python 3, then run the last two commands. Serve over localhost or HTTPS
with the `application/wasm` MIME type. All assets use relative paths.

Both rulesets use the desktop controls and embedded networks. As on desktop,
playing against an advanced opponent or enabling card counting starts a
background download for that ruleset (Standard 111 MB, House 127 MB).
Play continues without table moves or scores until the data is ready.
Open the endgame status below the board to retry or remove a table.

The browser stores verified, versioned Blobs in IndexedDB. A worker needs
temporary memory for the initial download and SHA-256 verification. Later
games read the index and individual compressed blocks from local storage.
Clearing site data or browser eviction causes another download on demand.

Pages serves the release files from the same origin. To include them locally,
run `python3 scripts/stage-tables.py` with Python 3.11+ after building.
Pass a directory with `standard-v1.packed` and `house-v1.packed` to reuse
desktop downloads. The regenerated Standard v2 file has the same digest as v1.
With the server running, use the same Playwright dependency as the Pages
workflow and run `node scripts/check-tables.cjs http://127.0.0.1:8022/`.
Set `CHROME_BIN` to your Chromium executable if needed.

## Install on macOS

Download `Palace-macOS-ARM64.dmg` from [GitHub Releases](https://github.com/mtandersson/palace-game/releases)
on Apple Silicon with macOS 12 or later. Open it and drag `Palace.app` to
Applications. The app is ad-hoc signed and has not been notarized by Apple.
Gatekeeper may block the first launch.

The bundled app uses Sparkle to check for and download signed updates.
Choose **Palace → Check for Updates…** to check manually. Older standalone
executables and local Cargo builds do not include the updater. Gameplay works
offline. Update checks contact GitHub.

## Install on Linux

For a portable x86-64 download, get `Palace-x86_64.AppImage` from
[GitHub Releases](https://github.com/mtandersson/palace-game/releases).
Run these commands from the download directory.

```sh
chmod +x Palace-x86_64.AppImage
./Palace-x86_64.AppImage
```

If FUSE is unavailable, run `./Palace-x86_64.AppImage --appimage-extract-and-run`.
The game uses the system's X11 or XWayland and OpenGL libraries. On NixOS,
use the flake below. Download a new AppImage to update.

With Nix flakes enabled, run Palace directly or install it in your profile
on x86-64 or ARM64 Linux. Append a tag such as `/v0.1.0` to select a published version.

```sh
nix run github:mtandersson/palace-game
nix profile add github:mtandersson/palace-game
```

For Flatpak on x86-64 Linux, download `Palace-x86_64.flatpak` from
[GitHub Releases](https://github.com/mtandersson/palace-game/releases).
From the download directory, run

```sh
flatpak install --user ./Palace-x86_64.flatpak
flatpak run io.github.mtandersson.Palace
```

The bundle uses Freedesktop 25.08 and needs X11 or XWayland. Install a new
bundle to update the game. Flatpak runs without network access and skips
automatic endgame table downloads. All opponents remain available.

To build the bundle locally on x86-64 Linux with Cargo, Flatpak and rsvg-convert
installed, run `bash packaging/flatpak.sh Palace-x86_64.flatpak`. On NixOS,
also install `patchelf` for the Freedesktop loader path.
For the separate source build, see the [Flathub packaging guide](packaging/flathub/README.md).

## Run locally

Install rustup, then run `cargo run --release`. Rustup reads the Rust version and required components from `rust-toolchain.toml`. CI, the Nix development shells and the Nix package use the same file. On Debian/Ubuntu, install the X11 and OpenGL build libraries first: `sudo apt-get install libx11-dev libxi-dev libgl1-mesa-dev`. Macroquad uses a native window, with X11 or XWayland as the initial Linux baseline. Use `cargo test --no-default-features` to test the rules without opening a window. CI builds Windows and Linux separately and cross-compiles the macOS app on Linux; a successful compile is not a GUI smoke test. A separate, optional CI job opens that app on a Mac when GitHub has one free.

### Nix and direnv

On x86-64 or ARM64 Linux, or Apple Silicon macOS, run `nix develop` from the repository root. If direnv is already hooked into your shell, inspect the checked-in `.envrc` and run `direnv allow` once instead. After that, entering the project directory activates the development environment. The first entry may download dependencies into the Nix store, but it does not install them into your system profile.

```sh
cargo run --release
cargo test --no-default-features
```

Nix needs the `nix-command` and `flakes` experimental features enabled. Linux still needs a working host OpenGL driver and an X11 or XWayland session. On a non-NixOS Linux distribution, a host OpenGL wrapper such as nixGL may be needed. Intel Mac and Windows can use the regular Cargo instructions above.

## Rules and architecture

Standard uses a 52-card deck with three hidden table cards, three open cards and three starting hand cards per player. House can change that number for all three rows. Play an equal or higher rank, or use a special card: a two resets the next player's required rank without removing the pile; a ten or four equal cards in a row clears the pile and the same player leads again. Refill to the starting hand size while the stock lasts. Play from your hand, then from open table cards, then flip hidden cards blindly. If you have no legal card, take the pile or try the top stock card while available. The first player to clear all their cards wins.

The rule engine owns legal moves and hidden information; the Macroquad client draws the board, collects input and animates cards. The computer uses only its own hand and public information. The computer and human use the same rules.

### Choose rules before starting

- **Standard** (default): pick up the pile or try the stock only if blocked.
- **House**: choose **Cards per row** from **1–8** during setup (default 3).
  That deals the same number in each player's hand, face-up row and hidden
  row, and sets the refill target for both players. Changing the number
  discards the current setup and deals fresh cards to both players. The
  House number is remembered for **New game**; Standard still uses three.
  Even with a playable card, you may pick up the nonempty pile
  instead of playing from hand or face-up cards. While playing from hand,
  you may also try the top stock card against a nonempty pile. If it fails,
  take it and the pile; if it succeeds, normal card effects apply.
  On the game's first turn, the opener may choose the stock instead of
  playing the lowest card from hand. Any stock rank can open and its usual
  effect applies. After clearing the pile with a ten or four of a kind,
  the same player leads again. When a player takes up the pile, the other
  player leads. In either case, the player who leads may play the top stock
  card blind instead of playing from hand, as long as stock remains.
  You cannot go out on a two, ten or ace, even as a group. Play a smaller
  group if possible. A last hidden two, ten or ace fails: take it and the
  pile and pass the turn. If stuck with just a forbidden card and no pile,
  **Pass** lets the other player lead. The game is drawn if all 40 other
  cards have been cleared and neither player has won.
  A **straight** is one card of each of at least three consecutive ranks,
  all from the same visible zone. Suits do not matter. Use 2 through 9 or
  jack through ace, never include or skip a ten, and never wrap. The lowest
  rank must be legal on the pile (so 2-3-4 beats an ace). The highest
  goes on top and still cannot be an ace if that would win.

**Both rulesets** use a draw convention once the stock runs out. The
third occurrence of the same playing position ends the game in a draw.
The same player must be next with the same lead restriction, the same
cards in each hand (in any order), identical table rows and the same pile
from bottom to top. Occurrences need not be consecutive.

The starting player and mandatory hidden reveals are unchanged. Choose a
preset before the first stack or start of play; **New game** keeps the
preset but unlocks it for the new deal.

[Swedish Bridge Federation: Vändtia rule sheet](https://www.svenskbridge.se/sites/default/files/group_page/field_sb_upload/vandtia.pdf)

## Playing with the mouse or keyboard

During Standard play, turn on **Autoplay** to play your only legal move
after a short pause. It starts off each game. Picking up the pile or
trying the stock counts as a choice, as does each hidden card. You can
switch Autoplay off at any time during play.

Your hand is sorted by rank (2 to ace). Before you start, drag a hand card
onto a face-up card. Valid targets light up while dragging. Drop elsewhere,
press Esc or right-click to cancel. You can also click the hand card,
then the face-up card.

- **House:** choose **Auto draw** at any point during setup to use the advanced
  computer's matching and refill strategy. All your face-up cards then
  return to your hand. You choose the final row. Drag a hand card to an
  empty slot or click the card and then the slot.
  Drag any single exposed card to your hand or another slot. A matching
  rank stacks. A different rank sends the entire destination pile back to
  your hand. Moving the last card leaves a slot empty. Fill every slot
  before starting. Stacking from hand refills as stock allows. Filling
  the last vacancy also refills a short hand.
  **Start game** returns extras to your hand before choosing the opener.
  Returned cards remain public knowledge.
- **Standard:** Arrange cards manually. Swap a hand card with a different
  rank on your own face-up row before stacking. Match either side to
  stack permanently and draw a replacement. The first stack ends swapping.

In House, Auto draw shows the same movements as manual placement. Press **M** to
skip the remaining animations. Drop a card on a visible card
back to fill that slot without revealing the hidden card.

Easy exchanges cards without stacking. House Medium and Hard can also stack during setup.
You see the original face-up cards, then each exchange. Incoming cards turn
face up on landing. A card you saw go back into the computer's hand stays
known until played. Reduced motion skips the flights and lists those cards
instead. The move-selection bot takes over only once play starts.

The desktop uses `Game::with_observed_setup` to represent exactly the public
information in this opening sequence. Headless `Game::new` and `with_rules`
preserve their legacy observations unless a caller opts into this public
setup. The seed, final deal and order are identical in both paths.

- **Single:** click a playable card, or drag it onto the play pile. Click or
  drag a face-down card to reveal it on your blind turn; the drag only shows its back.
  Drop elsewhere or press Esc to cancel without playing.
- **Pairs and groups:** right-click or Shift-click to mark cards of the same rank,
  then click the last matching card to play them together. Click a marked card or
  press Enter to play just the marked cards. You can also drag one of the marked
  cards to play the whole legal group, including a House straight. Esc clears
  marks when no drag is active.
- **House straights:** right-click or Shift-click cards in any order. Plain-click
  the final card or press Enter to play. Use Space to mark via the keyboard.
- **When available:** click the stock to draw blind, or pick up the pile with P.
  Marked cards take priority on Enter; clicking the stock explicitly draws instead.
- **Keyboard:** use Left/Right to move, Space to mark and Enter to play. H opens
  the rules. M toggles reduced motion, including automatic draws from the stock.

Use `cargo test --release` to run both the rules and desktop input tests. These
tests do not open a window.

## Card counting

Turn on **Card counting** to see the opponent's known cards with their full
rank and suit. The known cards are grouped first, not shown in the opponent's
private order. Unknown cards stay face down, even when a rank is likely.
Hover over a concealed card or the stock for estimated chances by rank, or
over the pile or cleared counter for counts by rank. Your own face-down
cards have the same odds as the opponent's, so hovering over yours shows
them only once the opponent has none left. Hovering over the pile
also lists every card in it, one row per move. Without card counting it
shows only the latest move. When a blind stock draw
is legal, the stock tooltip also estimates the chance of playing that card
without picking up the pile. It uses only information available to you.
In a crowded hand, thin edges separate the cards and corner ranks fit the
visible strip.

When the packed table covers your current Standard or House position, card counting
shows **Your endgame score** below the turn status. It displays the stored
expected points from 0 to 2 (loss = 0, draw = 1, win = 2), not a win
probability. Nothing is calculated or displayed when the table has no match.

## Offline endgame tablebase

Use the [tablebase guide](tools/tablebase/README.md) to generate and verify
the two-to-six-card Standard and House endgame tables with one Cargo command, resumable
checkpoints and optional block compression. The desktop game does not
require the table, and generated files are not tracked in Git.

When playing against an advanced bot or using card counting, Palace checks the ruleset’s optional
table. When no local file or override exists, Palace can download that
ruleset's table from GitHub Releases and verify it before caching it.
Set `PALACE_TABLEBASE_DOWNLOAD=0` to skip this background worker at runtime.

To build a desktop package without the download worker or its HTTP client,
omit the default `table-downloads` feature:

```sh
cargo build --locked --release --no-default-features --features desktop --bin palace
```

This build keeps all opponents and reads local packed tables at the paths
below. It skips the download cache. To reuse a cached file, point the
corresponding environment variable at it. Without a local table, bots use
their built-in strategies and card counting omits endgame scores.
The normal desktop build and browser downloads are unchanged.

Standard Medium and Hard check
`target/palace-tablebase/standard/standard-through-six.packed`.
Set `PALACE_STANDARD_TABLEBASE` to use a different local file.
The [Standard download](https://github.com/mtandersson/palace-game/releases/tag/standard-tablebase-v2)
is about 111 MB. Each bot uses its own strategy when the public
information rules out hidden assignments the table assumes possible.

House Medium, Hard and Neural automatically consult the packed table at
`target/palace-tablebase/palace-through-six-with-actions.packed` relative to the
working directory. Set `PALACE_TABLEBASE` to an alternate packed file path.
The game logs whether it opens the file when dealing and when the computer
takes a tablebase move. Lookups apply to supported endgames with empty
stock and two to six live cards after a clear. If the file or a legal
recommendation is unavailable, each level uses its own policy. Easy does
not consult the table.

## Maintainer release notes

[Release Please](https://github.com/googleapis/release-please-action) runs on
pushes to `main` in `mtandersson/palace-game`. It opens or updates a release
PR with the proposed Rust version and `CHANGELOG.md`. It acts as a GitHub App
so that CI runs on the release PR without manual approval. The App needs
read and write access to Contents, Issues and Pull requests on this
repository. Keep its ID in the Actions variable `RELEASE_APP_ID` and its
private key in the Actions secret `RELEASE_APP_PRIVATE_KEY`. Follow the
[commit conventions](AGENTS.md) to keep the notes relevant to players.

Browser-only changes deploy independently of the desktop version. Use
`build(web)` for the web client, `ci(web)` for deployment and `chore(web)`
for maintenance in both commits and PR titles. Release Please uses the type
to select desktop changes. Reserve `feat`, `fix` and `perf` for changes that
also affect desktop players and give them a game-specific scope.

Review the version, player-facing notes and breaking changes before merging.
Check that the PR's optional "macOS app" job has passed too. It is the only one
that opens the app on a Mac, and the release does not run it again.
Merging the release PR creates a `vX.Y.Z` tag and publishes the GitHub Release.
The release workflow then builds and attaches a Linux tar archive, a macOS DMG and
app ZIP, a Windows ZIP, a Flatpak and an AppImage. Check the upload job before announcing
the release. Keep the Actions secret `SPARKLE_PRIVATE_KEY` paired with
`packaging/macos/public-key.txt`. Replacing the key without a migration plan
can break updates for installed copies. The upload job signs the macOS ZIP, which Sparkle uses for updates, and
publishes `appcast.xml` after the packages.

## License

Palace's own code is licensed under the [MIT License](LICENSE).
The [playing-card artwork](assets/deck/README.md) is CC0, and the bundled
[Open Sans fonts](assets/fonts/README.md) are licensed under Apache-2.0.
These assets and third-party dependencies keep their respective licenses.
