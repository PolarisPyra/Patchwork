# Walking the map

1. Start at `map/AGENTS.md` and find the row for what you are changing.
2. Open that one card. Its `If you change this` section lists what else moves.
3. Before a change, open `effects/CONTEXT.md` for the cards it hits.
4. Read the code the card cites. If the card and the code disagree, the code wins: fix the card
   in the same change.

## Layers

Each layer depends only on the ones above it. A change that makes a lower layer import a higher
one is wrong, whatever else it fixes.

1. **Data and protocol**: `crates/patchwork-domain`, `crates/patchwork-protocol`
2. **Runtime**: `crates/patchwork-runtime`
3. **Engine**: `crates/patchwork-services`, `crates/patchwork-storage`, `crates/patchwork-socket`
4. **Client**: `crates/patchwork-client`
5. **Design and views**: `crates/patchwork-ui` (and `crates/quilt/`)
6. **App**: `crates/patchwork-app` on the desktop, `apps/android/guest` on the phone
7. **Binaries**: `apps/desktop`, `apps/android`

Each layer has a card in `objects/layers/`.

## Cards

Every card has the same sections, from `_templates/object.md` or `_templates/process.md`:

- a `status:` line: `verified <date> at <commit>`, `stale`, or `stub`;
- what it is, in one sentence;
- its shape, with cited paths;
- `If you change this`: what it hits, and the nearby part it does not hit.

A card names live code only. Something named but not wired is marked as such, and nothing is
built against it.

## Adding a card

Copy the template, cite the code, and add a row to the cluster's `_index.md` and, if it is a new
place to look, to `map/AGENTS.md`. Add a cluster only when it has real cards to hold.
