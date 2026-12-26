# Build servers and programs you ship

## Ship programs built without Ravust

Ravust is made for the builds you run all day while you write code. Build what you give to others with cargo and rustc alone. If Ravust ever has a fault, it then can't reach the people who use your program.

Set `RAVUST_OFF` and use a target folder that Ravust has never worked in:

```powershell
$env:RAVUST_OFF = '1'
cargo build --release --target-dir target-ship
Remove-Item Env:RAVUST_OFF
```

The separate folder matters. If the target folder already holds results from Ravust, cargo sees them as up to date and doesn't compile them again.

With `RAVUST_OFF`, Ravust passes every call straight on. If sccache was set up behind it, sccache stays in use.

On a build server that only makes releases, don't install Ravust at all.

## On a server that runs tests

Ravust is worth a try there if the server keeps its files from one run to the next. On a server that starts empty every time, every build is a first build, and those don't get faster.

```powershell
cargo install --locked --git https://github.com/tahakuzgun/ravust ravust
ravust setup
```

No command asks a question. The exit code is 0 when it worked, 1 when it didn't and 2 when the command line was wrong. `ravust status --json` and `ravust why --json` print one JSON object.

These variables are useful on a server:

| Variable | What it does |
|---|---|
| `RAVUST_COLD_DIR` | Puts the store into another folder |
| `RAVUST_COLD_GB=5` | Sets the limit of the store for this environment, in GB |
| `CARGO_INCREMENTAL=1` | Cargo leaves incremental compilation off when `CI` is set. Ravust can then share crates between folders, but it can't keep the ones above an edit. This switches it on again |
| `RAVUST_COLD_PACK=0` | Starts no work after the build, so no process is left when the job ends |

`RAVUST_COLD_PACK=0` also leaves out what makes the next edit short. That's fine when nobody edits there.

## One store for each level of trust

Whoever can write to the store can change the programs that are built from it. Give jobs that run code from strangers, such as pull requests from forks, a store of their own, and never let a release job read it:

```powershell
$env:RAVUST_COLD_DIR = "D:\stores\pull-requests"
cargo test
```

Don't share a store over the network. Ravust doesn't support that yet.
