# Dungeon404: tester guide

Thank you for playing. Dungeon404 is a text-mode dungeon crawl set inside a badly run game show. It has four floors and an ending. What you do on one floor changes the next ones, and that is the main thing we want to test.

**We are testing the game, not you.** Being lost, bored or annoyed is useful: write it down. There are no spoilers in this guide.

## Before you start
- **Time:** we aim for one to three hours for the whole game, but nobody has timed it yet. You can stop at any point: the game saves after every action.
- **Terminal:** at least 80 columns by 24 rows. About 100 by 35 is more comfortable, and shows the whole line of key hints.
- **Cost and network:** none. The game runs offline and sends nothing anywhere.
- **Form:** open the [feedback form](FEEDBACK_FORM.md) now and keep it beside you. It asks about each floor, and those answers are best written as you finish one.

## Start the game
Make a new, empty folder and start the game from inside it. Your save goes into the folder you start from.

**If you were sent the program** (a file called `dungeon404`, for 64-bit Linux, Ubuntu 24.04 or as recent), put it in that folder and run:

```
chmod +x dungeon404
./dungeon404
```

**If you have access to the source code**, install Rust from <https://rustup.rs> and a C compiler, then run this in the source folder:

```
cargo build --release
```

The program is then `target/release/dungeon404`. Start it from your empty folder by its full path. It has only been tried on Linux; macOS and Windows may work, and we would like to know if they do.

To go on later, start it again from the same folder. To begin a new game, add `--new`.

The side panel should say **Narrative: offline rules**. If it says anything else, stop and tell us, unless you were asked to play with the model.

## Keys
| Key | What it does |
|---|---|
| arrows or `h` `j` `k` `l` | move; walk into an enemy to attack, into a door to open it |
| `t` | talk to someone next to you |
| `1`–`9` | choose a reply, or buy at the sponsor stand |
| `Esc` | in a conversation, walk away. **On the map it quits the game**, like `q` |
| `g` | pick up what you are standing on |
| `u` `e` `d` `v`, then a number | use, wear, drop or give the item with that number |
| `s` | your class's skill |
| `.` | wait a turn |
| `>` | leave through the exit, standing on it |
| `o` / `b` | at the sponsor stand: open the free box / bring the stand back before your first turn |
| `r` | after a defeat, start the floor again |
| `q` | quit; your game is saved |

## Reading the map
| Sign | What it is |
|---|---|
| `@` | you |
| letters | people and enemies; the side panel names them |
| `#` `+` `'` | wall, closed door, open door |
| `^` | a hazard: stepping on it hurts |
| `>` | the exit |
| `%` | someone who is dead |
| other signs | things to pick up |

## How a floor works
1. Talk to people. They hand out tasks, and some replies show your odds of success.
2. To leave, you need the floor's pass, and its boss must be out of the way. The side panel says what the exit still needs.
3. Between floors you see what changed on the next one. Then you can shop and open a free box.

Dying is not the end: `r` starts the same floor again, as often as you like.

## While you play
- Play the way you want to. You do not have to see everything or be nice to anyone.
- Try not to ask us for help. If you are stuck for more than ten minutes, note where, then ask.
- After each new floor, write down anything that seemed to happen **because of something you did earlier**. "Nothing" is a good answer too.
- Note the lines that made you laugh, and the ones that fell flat.

## When you are done
Fill in the rest of the form, even if you did not finish the game. Send it back with these two files from your game folder, after quitting the game:
- `dungeon404.sqlite3`, your save, which lets us replay your game step by step;
- `dungeon404.log`, a technical log.

They hold your moves and choices in the game and nothing personal. Leave them out if you prefer.

---

## Only if you were asked to play with the model
In this mode, an OpenAI model adjusts each new floor and writes some of the lines. It needs your own OpenAI API key; please never send the key to anyone. A full game has cost about $0.05 so far. The game asks before it goes over $2 in one session.

1. Copy `config.example.toml` from the source folder to your game folder, name it `config.toml`, and change `provider = "offline"` to `provider = "openai"`.
2. Put your key in the environment variable `OPENAI_API_KEY`.
3. Start the game from that folder. The side panel shows the model provider and what you have spent.

Between floors, the game may wait up to a minute for the model. `Esc` stops waiting and uses the offline rules for that floor. The screen between floors says which of the two was used: please note it on the form.
