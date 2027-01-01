# Contributing

The most useful thing you can send me is a project where Ravust builds a wrong program. After that come projects where it's slower than cargo alone, and builds that fail only with Ravust. There's an [issue form](https://github.com/tahakuzgun/ravust/issues/new/choose) for each, with the commands that collect what I need.

I work on this alone. If you plan a larger change, open an issue first so you don't spend a weekend on something I can't take.

## Build and test

On Windows you need the Rust toolchain named below and Microsoft's build tools. On Linux the toolchain and a C compiler are enough. Tests of parts that don't work there yet are left out.

```powershell
git clone https://github.com/tahakuzgun/ravust
cd ravust
cargo build --release
cargo test
```

The tests build many small projects with and without Ravust and compare the programs, so they take a while. They have their own store and don't touch the one you use every day.

Ravust keeps the crates above an edit only with compiler releases it was tested with. The list is `TESTED` in `src/meta.rs`, at the moment Rust 1.100 and 1.101. Run the tests with one of those.

To try your build on a real project without changing any setting:

```powershell
$env:RUSTC_WRAPPER = "C:\path\to\ravust\target\release\ravust.exe"
$env:RAVUST_COLD_DIR = "C:\path\to\a\test\store"
cargo build
```

Use a separate store for this. A bug in your version can then never reach the programs you build with the installed one.

## What happens to your pull request

GitHub builds it on Windows and Linux and runs the suites that fail when Ravust makes a wrong program, with each tested Rust release. It also compares random edits with cargo and builds ripgrep with cargo, with main and with your change. A comment then says what failed, how many crates were compiled and how long it took. On your first pull request I have to press a button before any of this starts.

You can run the same things yourself:

```powershell
cargo clippy --all-targets -- -D warnings
python .github/scripts/ci.py suites quick 1/1
python .github/scripts/ci.py compare --tool target/release/ravust.exe
```

When the check `ci` is green, I read the change. Every suite runs again at night, on main.

## The one rule

When Ravust isn't sure, rustc has to compile the crate. A missed chance costs a few seconds. A wrong program can cost somebody a day, and they may never find out why.

So a change that makes Ravust skip more work needs:

1. The reason why skipping is right, in [docs/why-it-is-correct.md](docs/why-it-is-correct.md). If it depends on how rustc works inside, link the place in rustc's source.
2. Tests for the cases where skipping would be wrong. `tests/attack.rs` has many small projects made to fool the tool. Add yours there.
3. A run of the random edits (`python bench/random_edits.py <folder> <seed> <minutes>`) and of `python bench/audit.py` on at least one real project. Put the result lines into the pull request. GitHub runs a short version of both, which isn't enough for this kind of change.

A bug fix needs a test that fails before the fix and passes after it. Please don't loosen an existing test to make a change pass. If you think a test is wrong, tell me why in the pull request.

## Code

- `unsafe` lives only in `crates/os`, and every block says why it's safe.
- No `unwrap`, `expect` or `panic!` outside tests. A fault in Ravust shouldn't end anybody's build. Fall back to rustc.
- Commands never ask a question, because scripts and coding agents use them.
- Every new message should make sense to someone who has read only the README. Say what happened, and if the user can do something about it, say what to type.

## Speed claims

If your change is about speed, measure the same step with and without it, at least three times, and give the median. Tell me the processor, the project and whether a virus scanner was running. A scanner once added five seconds to every new program on my test computer and made plain cargo look much slower than it is, so I ask about it every time.

## License

By sending a change you agree that it's published under MIT or Apache-2.0, like the rest of Ravust.
