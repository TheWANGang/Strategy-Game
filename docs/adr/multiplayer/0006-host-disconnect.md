# ADR 0006: When the host disconnects

Status: **Superseded by [0014](../netv2/0014-persistence-reconnect.md)**

Builds on [ADR 0002](0002-authority-voted-host.md) (a voted host holds the full state)
and [ADR 0003](../net/0003-transport-webrtc-star.md) (players connect only to the host).

## Context

The host is the only peer that holds the full game state, including information no
player has seen (for example the random seed, or a deck's order). Players hold only
their own views, so the full state cannot be rebuilt from them.

Because connections form a star, when the host drops, every player loses their only
connection to the game at once. Players can't tell from their own side whether the
host is down or their own network is.

"The host disconnected" covers cases that need different answers:

| Case | Example | Typical length |
|------|---------|----------------|
| Blip | Wi-Fi drop, tab reload, laptop sleeps | seconds to minutes |
| Absence | Host goes to bed, closes the game | hours to days |
| Loss | Host's browser storage is cleared, device lost, host quits the group | permanent |

Players can disconnect too, but that's the easy case: the host still has everything
and brings them up to date when they return.

## Decision

### 1. Rules that apply whatever we choose below

These are cheap now and expensive to add later. They make blips harmless, and they
leave room for any of the handover options.

1. **Save before acknowledging.** The host writes each accepted command to durable
   storage (IndexedDB in the browser, a file natively) *before* telling anyone it was
   accepted. If the host crashes and restarts, it resumes exactly where players
   believe the game is, and never "forgets" a move that players were told happened.
2. **Host terms.** Each period of hosting has a term number, which goes up whenever
   the host changes. Every message from the host carries it. Clients ignore messages
   from an older term. This stops a former host that comes back online from running a
   second, diverging copy of the game.
3. **Commands can safely be sent twice.** Each command carries an ID chosen by the
   client. After reconnecting, a client re-sends commands that were never
   acknowledged; the host recognises IDs it already processed and doesn't apply them
   again.
4. **Reconnecting uses sequence numbers.** A returning client says which sequence
   number it last saw. The host sends what it missed, or a fresh copy of the
   player's view.
5. **Players see what's happening.** When the host is unreachable, every client shows
   that the game is paused and how long the host has been gone. Nothing happens
   silently.
6. **The host never changes automatically.** Moving the host role to someone else
   is always a decision by the players, made in the interface and visible to everyone.
   This keeps the trust explicit (as in ADR 0002), and it avoids two hosts running at
   once after a network split.

### 2. What happens to the game

The game **pauses** until the host returns. The host's saved state (rule 1) means it
resumes exactly where it stopped, whether after seconds or days.

If the host can't or won't return, the players can **hand over** the host role:

- The current host can **export** the full game state as a file and give it to a
  newly voted host, who **imports** it and continues with the next term number.
  This works for absences planned in advance ("I'm away next week").
- If the host is lost without exporting, the game is lost. Option C below would fix
  this, and is deferred, not rejected.

This is option A plus manual handover, from the options below.

## Options considered

### A. Pause and wait for the host (chosen, with manual handover)

- Simple: no extra protocol beyond the rules in part 1.
- Blips and absences are handled fully: the game resumes exactly.
- Nobody but the host ever holds hidden information.
- **But:** if the host is lost without exporting, the game is gone. And in games
  played over days, nobody can move while the host is offline.

### B. A co-host who keeps a live copy

A second voted player receives every change the host makes. If the host is lost, the
players vote to promote the co-host.

- Handles loss, and the game can continue quickly.
- **But:** two people now see everything, and if the co-host also plays, they have an
  unfair advantage. Promotion has to be fenced carefully with term numbers, or both
  might act as host after a network split. And if both leave, the game is still lost.

### C. Encrypted backup shared among players (deferred)

After each accepted command, the host sends every player an encrypted copy of the
full state. The decryption key is split among players using threshold secret
sharing (Shamir's scheme): any *k* of *n* players can combine their shares to recover
it, and fewer than *k* learn nothing.

When the host is lost, the players vote a new host. *k* players send their key shares
to the new host, who decrypts the most recent backup any player holds and continues
with the next term number.

- Handles loss, with no extra person able to read the state during play.
- Every player holds a copy, so the backup survives as long as anyone does.
- **But:** any *k* players who collude could decrypt the state mid-game and cheat.
  Choosing *k* as a majority means collusion needs most of the table. It adds real
  cryptography to get right, review and test, and the full state is sent to everyone
  after every command (likely small for a turn-based game, but that depends on the rules).
- Doesn't help with games over days: a new host is still needed for anyone to move.

### D. Rebuild the state from what players know

Not possible: some hidden information has been seen by nobody.

### E. A dedicated server

Removes the problem, at the cost of running a server. Rejected in ADR 0002.

## Consequences

- `host` must have durable storage on both web and native from its first version,
  and must save before acknowledging. Storage in the browser can be cleared by the
  user or the browser, so exporting is also a backup.
- `protocol` needs term numbers on host messages, command IDs, sequence numbers on
  reconnect, and messages for export, import and handing over the host role.
- `client` must keep unacknowledged commands, re-send them on reconnect, ignore older
  terms, and show the paused state.
- `lobby` must support voting for a new host during a game, not only at the start, and
  marking the game as continuing from an imported state.
- Nothing here closes off option B or C later: both are built on the same term numbers,
  saved state and export format.
- Games played over days will stall whenever the host is offline. That question is
  still open and may push us toward option C, or toward revisiting ADR 0002.

## Open questions

1. How long should a host be gone before clients offer to vote a new host? Should the
   game offer it at all before the host has been gone a while?
2. Is losing a game when the host vanishes without exporting acceptable for now, or
   is option C needed from the start?
3. Should a former host who comes back be allowed to reclaim the role, or does the
   new term stand until the players vote again?
4. Typical number of players per game. This decides whether a threshold for option C
   is meaningful: with two or three players, any useful threshold is nearly everyone.
