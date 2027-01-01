<p align="center">
  <img src="assets/banner.png" alt="Ravust makes Rust builds on Windows faster. It compiles only what changed and reuses the rest. Measured on five everyday projects against cargo alone, with a Bevy game named beside them. 4 to 15× faster in a second copy: Rust + C 15×, miniserve 6.3×, nushell 6.3×, ripgrep 4.7×, Tauri 4×; Bevy game 26×. 1.5 to 6× faster back on a branch: ripgrep 6×, nushell 4.2×, Rust + C 2.7×, miniserve 2.6×, Tauri 1.5×; Bevy game 13×. Up to 1.9× faster after a small edit: Tauri 1.9×, nushell 1.6×, miniserve 1.3×; Bevy game 4.9×. 28 to 79% smaller build folder: Tauri 79%, miniserve 73%, nushell 57%, Rust + C 54%, ripgrep 28%; Bevy game 78%." width="900">
</p>

<p align="center">
  <a href="https://crates.io/crates/ravust"><img src="https://img.shields.io/crates/v/ravust?color=e2552b" alt="Version on crates.io"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20(early)-4a1f16" alt="Windows, and early support for Linux">
  <img src="https://img.shields.io/badge/rust-stable-4a1f16" alt="Stable Rust">
  <img src="https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-4a1f16" alt="MIT or Apache-2.0">
  <a href="https://rustyard.store/apps/ravust/"><img src="https://rustyard.store/badge.svg" alt="Listed on Rustyard"></a>
</p>

<p align="center">
  <a href="https://tahakuzgun.github.io/ravust/"><b>Website</b></a> ·
  <a href="#problem">What changes</a> ·
  <a href="#results">Results</a> ·
  <a href="#how">How it works</a> ·
  <a href="#safety">Safety</a> ·
  <a href="#tested">Tests</a> ·
  <a href="#sccache">sccache</a> ·
  <a href="#roadmap">Roadmap</a> ·
  <a href="#start">Start</a>
</p>

**Ravust makes Rust builds faster, on Windows and in a first part on Linux.** It compiles only what changed and reuses the rest, and you keep typing `cargo build`.

I'm building a game engine in Rust, called Raven. It has 594 crates, and waiting for builds slowed my work down a lot. That's why I started Ravust.

> [!NOTE]
> Ravust is young. Everything on this page works on Windows. On Linux it only [keeps the crates above an edit](#linux) so far. All numbers and pictures here were made on Windows and say nothing about Linux. If it's slow in your project or ever builds something wrong, please [tell me](https://github.com/tahakuzgun/ravust/issues). I fix wrong results before anything else.

<a id="problem"></a>

## <img src="assets/icons/wait.svg" width="34" align="top" alt=""> What changes for you

<p align="center">
  <img src="assets/gain.gif" alt="Three waits, first with cargo, then with Ravust. A changed line in a small Bevy game: 11.3 seconds, then 2.3 seconds. A second copy of a project with 594 crates: 10 minutes 16 seconds, then 17.7 seconds. The build folder of the small game: 16.4 GB, then 3.6 GB." width="900">
</p>

**You change a line.** In a small Bevy game cargo needs 11.3 seconds for that, because it joins hundreds of libraries you didn't touch. Ravust has joined them beforehand, and you wait 2.3 seconds.

**You open a second copy of a project**, for example to work on two branches at once. Cargo compiles everything again, although the finished result lies in the folder next to it. With 594 crates that takes 10 minutes 16 seconds. Ravust takes the finished result, and the copy is ready in 17.7 seconds. (A crate is a Rust package, the piece the compiler works on.)

**The build folder fills your disk.** The one of the small game shrinks from 16.4 GB to 3.6 GB.

Cargo isn't doing anything wrong. It can't know that the result would be the same, so it makes it again. Ravust checks first, and takes the one that's already there.

<a id="results"></a>

## <img src="assets/icons/spark.svg" width="34" align="top" alt=""> How much faster it gets

<p align="center">
  <img src="assets/race.gif" alt="Two races, building a project in a second folder. nushell: cargo 126 seconds, cargo with Ravust 20 seconds, 6.3× faster than cargo. Raven, 594 crates: cargo 10 minutes 16 seconds, with Ravust 17.7 seconds, 35× faster than cargo." width="900">
</p>

### Seven projects, eleven situations

The large number says how many times faster a build was than with cargo alone, so 2× means half the time. Below it are the times: cargo alone, cargo with sccache, and cargo with Ravust. Blue means it took about as long as one of the first two. Raven is my game engine, the project with 594 crates in the rest of this page.

<p align="center">
  <picture>
    <source media="(max-width: 600px)" srcset="assets/table-phone.png">
    <img src="assets/table.png" alt="Seven projects in eleven situations, with cargo, with sccache and with Ravust. Of 69 cells 45 are faster or smaller and 24 about the same. Largest gain: build in a second folder with Raven, 35× faster. The whole table follows as text." width="900">
  </picture>
</p>

Times are on the clock, on Windows with an Intel i5-12400F and Rust 1.101. Every number is the middle of the runs I made: one to four with Ravust, one to two with cargo and with sccache. The work Ravust does after a build had finished before the next step.

<details>
<summary><b>The same table as text</b></summary>

<br>

Seconds with cargo / sccache / **Ravust**. The last line is in GB. Ravust's number is bold where it's the lowest by at least 4%.

| | ripgrep | C libraries | miniserve |
|:--|---:|---:|---:|
| Change a line in the program | 1.3 / 1.3 / 1.3 | 0.8 / 0.7 / 0.7 | 3.4 / 3.4 / **2.7** |
| Change a line in a shared crate | 1.8 / 1.9 / **1.2** | n/a | n/a |
| Add a line to a shared crate | 1.8 / 1.9 / **1.2** | n/a | n/a |
| Build the tests after a change | 1.3 / 1.3 / 1.3 | 0.6 / 0.5 / 0.6 | 3.6 / 3.5 / **2.9** |
| Build in a second folder | 8.0 / 3.8 / **1.7** | 24 / 5.3 / **1.6** | 36 / 20 / **5.6** |
| First edit in that folder | 1.9 / 3.0 / **1.3** | 0.8 / 0.7 / 0.8 | 5.4 / 5.3 / **4.6** |
| Go back to a branch | 3.6 / 2.8 / **0.6** | 0.8 / 0.7 / **0.3** | 5.3 / 5.2 / **2.0** |
| First build of another branch | 3.7 / 4.2 / 4.2 | 2.5 / 2.6 / 2.6 | 32 / 36 / 34 |
| Very first build | 8.0 / 9.0 / 8.4 | 24 / 48 / 25 | 36 / 41 / 38 |
| First edit after a long build | 1.4 / 1.3 / 1.4 | 0.8 / 0.7 / 0.8 | 5.4 / 5.3 / **4.6** |
| Size of the build folder, GB | 0.37 / 0.36 / **0.27** | 0.36 / 0.36 / **0.17** | 4.3 / 4.3 / **1.2** |

| | Tauri app | Bevy game | nushell | Raven |
|:--|---:|---:|---:|---:|
| Change a line in the program | 6.2 / 5.9 / **3.2** | 11.3 / 11.2 / **2.3** | 9.1 / 9.2 / **5.8** | 5.7 / 5.5 / 5.4 |
| Change a line in a shared crate | n/a | n/a | 17.7 / 22 / **8.8** | 15.0 / 17.3 / **12.9** |
| Add a line to a shared crate | n/a | n/a | 19.4 / 22 / **11.8** | 15.0 / 17.2 / **12.9** |
| Build the tests after a change | 5.2 / 5.1 / **3.0** | 10.4 / 10.5 / **1.3** | 10.4 / 10.6 / **5.6** | 5.9 / 5.8 / 5.8 |
| Build in a second folder | 59 / 26 / **14.7** | 123 / 31 / **4.7** | 126 / 85 / **20** | 616 / 196 / **17.7** |
| First edit in that folder | 7.8 / 7.9 / **5.1** | 11.2 / 11.2 / **2.4** | 19.8 / 62 / **15.0** | 15.0 / 127 / **13.2** |
| Go back to a branch | 7.7 / 7.7 / **5.0** | 11.3 / 11.1 / **0.9** | 44 / 15.5 / **10.4** | 98 / 9.4 / **5.5** |
| First build of another branch | 26 / 28 / 26 | 94 / 102 / 98 | 44 / 50 / 45 | 100 / 102 / 100 |
| Very first build | 59 / 68 / 61 | 123 / 138 / 125 | 126 / 141 / 136 | 616 / 637 / 620 |
| First edit after a long build | 7.8 / 7.9 / **5.1** | 11.2 / 11.2 / **2.4** | 9.1 / 9.3 / 8.9 | 5.7 / 5.6 / 5.6 |
| Size of the build folder, GB | 6.5 / 6.5 / **1.3** | 16.4 / 16.4 / **3.6** | 10.7 / 10.7 / **4.6** | 8.9 / 7.2 / **4.1** |

Two rows depend on what happened before:

- For nushell, "first edit in that folder" was measured after an edit in the old folder, which Ravust can build on. Without one it took 27 seconds.
- "First build of another branch" was measured in a folder that had been compiled there. In a folder that Ravust had just filled from its store, the compiler has none of its own notes yet, and Raven's took 121 seconds. Filling that folder took 18 seconds instead of cargo's 616.

</details>

### Who it's for

If you build with `cargo` on Windows, Ravust is meant for you. On Linux it's for people who like to try early software. It helps most when a project is large, when you work on several branches at once, or when AI agents each build the project in a folder of their own.

### Where it doesn't help

- **The very first build on a computer** takes about as long as with cargo. It was slower in 3 of 7 projects, at worst 0.92× with nushell (126 s → 136 s). Nothing is stored yet.
- **A branch you've never built** isn't faster either, and it was slower in 2 of 7 projects, at worst 0.88× with ripgrep (3.7 s → 4.2 s). I'm working on it.
- **A changed public signature, type or macro** means the crates above really have to be compiled.
- **Release builds** compile the same crates after an edit as they would without Ravust. In a second folder they still come from the store.

<a id="how"></a>

## <img src="assets/icons/bulb.svg" width="34" align="top" alt=""> How it works

Seven ideas, each with its problem first. In the pictures, orange is compiled and green is taken over.

### <img src="assets/icons/graph.svg" width="28" align="top" alt=""> Keep the crates that can't notice your edit

<p align="center">
  <img src="assets/graph.gif" alt="You edit the lowest of seven crates. Cargo compiles all seven. With Ravust one is compiled and the six above it stay. On nushell: 17.7 seconds with cargo, 8.8 seconds with Ravust." width="900">
</p>

You change the inside of a function, and cargo compiles every crate above it, although they only call that function by name and would come out the same.

Ravust compares the part of your source that other crates can see. If that part is the same, the crates above stay and only the program is linked again. When you do change something they contain, such as a generic function, it looks into their compiled code to find the ones that hold a copy. On nushell this takes an edit in a shared crate from 17.7 seconds to 8.8 seconds.

### <img src="assets/icons/numbers.svg" width="28" align="top" alt=""> Correct the line numbers instead of compiling

<p align="center">
  <img src="assets/lines.gif" alt="A new line moves all lines below it. Cargo compiles the finished code again. Ravust only changes line 41 to 42 and line 43 to 44 in it. On nushell: 19.4 seconds with cargo, 11.8 seconds with Ravust." width="900">
</p>

Add a line at the top of a file and everything below moves down by one. The code does the same as before, but error messages and debug information hold line numbers, so the crates that contain them would have to be compiled.

Ravust writes the new numbers straight into the finished machine code. On nushell, a new line in a shared crate went from 19.4 seconds to 11.8 seconds.

### <img src="assets/icons/chain.svg" width="28" align="top" alt=""> Link the dependencies once

<p align="center">
  <img src="assets/link.gif" alt="After an edit, cargo has hundreds of libraries joined again. Ravust joins them once, and after that only your part. In a Bevy game: 11.3 seconds with cargo, 2.3 seconds with Ravust." width="900">
</p>

The last step of a build is the linker. It joins your code with all libraries, hundreds of them in a Bevy game, and it starts from the beginning after every edit.

Ravust links the libraries once, while nobody is building, into one file that always loads at the same address. After that only your own code has to be linked. That's how a one-line change went from 11.3 seconds to 2.3 seconds. Bevy has a `dynamic_linking` feature for the same problem. Ravust needs no change in your project and works with other large programs too.

### <img src="assets/icons/folders.svg" width="28" align="top" alt=""> Treat every folder as the same project

<p align="center">
  <img src="assets/store.gif" alt="Three folders of one project. With cargo each one compiles everything. With Ravust the results lie once in a store and every folder uses them. With 594 crates: 10 minutes 16 seconds with cargo, 17.7 seconds with Ravust." width="900">
</p>

A second checkout or a git worktree is a new project for cargo. Three folders mean the same work three times.

Ravust keeps the results in one store on your disk. Libraries from there are linked into the new folder, not copied, so they take next to no extra space. Your own crates come along, and so do build scripts and the C libraries they made. The project with 594 crates builds in 17.7 seconds this way instead of 10 minutes 16 seconds.

### <img src="assets/icons/moon.svg" width="28" align="top" alt=""> Do the slow work while you read the result

<p align="center">
  <img src="assets/quiet.gif" alt="With cargo the computer does nothing while you read. Ravust does slow work in that time, stops when you build and goes on afterwards. The build folder of a Bevy game shrinks from 16.4 GB to 3.6 GB." width="900">
</p>

Between two builds you read and type, and the processor has almost nothing to do.

Ravust leaves a process with the lowest priority behind. It prepares the next link, compresses the build folder and gets the compiler ready for the crates you've been editing. The moment you start another build, it stops. The build folder of the Bevy game went from 16.4 GB to 3.6 GB.

### <img src="assets/icons/back.svg" width="28" align="top" alt=""> Keep the last state of a branch

<p align="center">
  <img src="assets/branch.gif" alt="You look at another branch and come back. Cargo compiles yours once more. Ravust kept it and puts it back. With 594 crates: 98 seconds with cargo, 5.5 seconds with Ravust." width="900">
</p>

Look at another branch and come back, and cargo compiles what you had an hour ago.

Ravust keeps the earlier result beside the new one and takes it back when everything that went into it is the same again. With 594 crates that's 5.5 seconds instead of 98 seconds.

### <img src="assets/icons/lens.svg" width="28" align="top" alt=""> Check the macros, don't trust them

<p align="center">
  <img src="assets/macro.gif" alt="A macro could read any file and tell nobody. Ravust looks at the Windows functions it can call. If none of them opens files, the result is reused. If one could, the files are checked." width="900">
</p>

A procedural macro is code that runs while you build. It can read a file and never tell the compiler, so an old result could be wrong without anybody noticing. Giving up on every crate with a macro would make Ravust useless.

But a macro is a library, and a Windows library lists every system function it can call. If nothing on that list can open a file or load more code, the macro can't have read one. If something can, Ravust compares the files it might have read.

## <img src="assets/icons/pair.svg" width="34" align="top" alt=""> Planned for Rust, working in Ravust

"Your edit can't be seen from outside, so don't compile everything above it." That's the goal of ["Relink, don't Rebuild"](https://goals.rust-lang.org/2025h2/relink-dont-rebuild.html), a plan of the Rust project for the compiler itself. It isn't in Rust yet: in December 2026, none of the steps in its [tracking issue](https://github.com/rust-lang/rust/issues/158844) were ticked.

Ravust already does these parts of it, on the stable Rust you have installed:

| What the plan wants | In Ravust today |
|---|---|
| You change the inside of a function, and the crates above it aren't compiled again | ✅ Yes |
| You change comments, or lines move, and the crates above it aren't compiled again | ✅ In most cases. It corrects the line numbers in the finished code |
| The same for `cargo check` | ✅ In most cases |

The plan goes further than that, for example when a dependency gets a new version. Ravust doesn't do that part.

<a id="safety"></a>

## <img src="assets/icons/shield.svg" width="34" align="top" alt=""> Is it safe?

A tool that skips work could hand you an old or a wrong program, and you'd look for a mistake in your code that isn't there. This is what I do against that:

<p align="center">
  <picture>
    <source media="(max-width: 600px)" srcset="assets/safe-phone.png">
    <img src="assets/safe.png" alt="In doubt Ravust compiles, just like cargo. 685 files of nushell were the same as cargo's. More than 30 traps fooled it once, and each one is a test now." width="900">
  </picture>
</p>

- **When Ravust isn't sure, it compiles.** It hands the crate to rustc, as cargo would.
- **I compare it with cargo.** A script makes random edits, builds with Ravust, builds again without it and compares the results. The numbers are under [What I tested](#tested).
- **I try to fool it.** I write edits and small projects that should get a wrong program out of it, and another script makes up thousands more, some with C++ in them. They found real mistakes until the last days before this version. Those are repaired, and each one has a test now.

<a id="tested"></a>

### <img src="assets/icons/lens.svg" width="28" align="top" alt=""> What I tested

Version 0.1.0 went through these checks on Windows before its release. Since then GitHub runs my own tests and the made-up projects for every change, on Windows and Linux:

| What | How much, and the result |
|:--|:--|
| **My own tests**<br>Small projects, each with an edit that is hard to get right: macros, generic functions, build scripts, moved folders, stopped builds. | 48 groups with Rust 1.101, 31 of them again with 1.100, 856 test runs<br>**All green** |
| **Two real programs**<br>Random edits in nushell and in a small Bevy game. After each one, the program from Ravust and the one from cargo did the same work. | 16 builds, 308 runs compared<br>**Same output, same exit codes** |
| **nushell, file by file**<br>Every compiled crate and program of its own, built with and without Ravust. | 685 files<br>**All the same** |
| **Made-up projects**<br>A script invents projects and edits, many with C++ inside, and compares each result with cargo's. | 502 comparisons in the last exam, more than 10,000 builds in the last days before it<br>**No wrong program** |

<details>
<summary><b>What these tests look for, and what I measured</b></summary>

<br>

- The order in which C++ and Rust code starts before `main`, compared with cargo's program.
- Files that a power cut leaves full of zeros, in the store and in the build folder.
- A library that the linker still holds open while cargo wants to replace it.
- A build that is stopped in the middle, and two builds in one folder at the same time.
- An edit that is taken back, and a branch that changes between two builds.
- Macros that read files, variables or the folder they lie in.

The speed table comes from seven projects: ripgrep 15.1.0, miniserve 0.35.0, nushell 0.118.0, a Tauri 2.13.1 app, a small game with Bevy 0.20.1, a small program with the C libraries of aws-lc-rs and git2, and Raven, my engine with 594 crates.

</details>

<a id="sccache"></a>

## <img src="assets/icons/speed.svg" width="34" align="top" alt=""> Ravust and sccache

I used [sccache](https://github.com/mozilla/sccache) in my own engine before I wrote Ravust, and it's a good tool. It stores compiled dependencies, for you or for a whole team.

Ravust has a different aim. It tries to make the whole build on your computer shorter: the crates above your edit, the linker, a new folder, the way back to a branch and the size of the build folder. Storing results is only one part of that.

You can use both together. sccache also works in full on Linux and macOS, shares one cache with your team, handles C, C++ and CUDA projects and spreads a build over several computers. Ravust does none of that, so if you need it, keep sccache.

If sccache is set up in cargo's configuration, `ravust setup` finds it and keeps it working behind Ravust. If you set it with the `RUSTC_WRAPPER` variable, setup tells you what to change.

<a id="roadmap"></a>

## <img src="assets/icons/road.svg" width="34" align="top" alt=""> Roadmap

What works already, what I'm working on, and what comes after it in the order I want to do it. I don't promise dates. The [roadmap issue](https://github.com/tahakuzgun/ravust/issues/20) links each step and every known fault.

<p align="center">
  <picture>
    <source media="(max-width: 600px)" srcset="assets/road-phone.png">
    <img src="assets/road.png" alt="A road with stops. Done: one shared store, crates above an edit stay, line numbers corrected, dependencies linked once, smaller build folder, back to a branch, first release. Here now: no row slower than cargo. Still to come: Measure your own project, Linux, then macOS, A shared cache for teams, C and C++ projects. The list below says the same." width="900">
  </picture>
</p>

- [x] **One shared store.** Compiled results are kept once and used in every folder
- [x] **Crates above an edit stay.** When the edit can't be seen from outside
- [x] **Line numbers corrected.** In the finished code, without compiling
- [x] **Dependencies linked once.** After an edit only your own part is linked
- [x] **Smaller build folder.** Compressed while nobody is building
- [x] **Back to a branch.** The earlier result is still there
- [x] **First release.** For Windows, checked against cargo's own results
- [x] **Crates above an edit stay on Linux, too.** The first part that works there
- [ ] **No row slower than cargo** (this is where I am now)
  - [ ] Most work: very first build, first build of another branch
  - [ ] If Ravust can't win a row, it should take no longer than cargo
- [ ] **Measure your own project**
  - [ ] One command that runs these tests on your code and your computer
  - [ ] Cargo, sccache and Ravust side by side
- [ ] **The rest on Linux, then macOS**
  - [ ] The shared store and `ravust setup`
  - [ ] Link the dependencies once with the linkers used there
  - [ ] Keep build folders small on their file systems
  - [ ] The same comparison with cargo before a release
- [ ] **A shared cache for teams**
  - [ ] One store for several computers and build servers
  - [ ] Rules for whose results a computer may trust
- [ ] **C and C++ projects**
  - [ ] Keep compiled C and C++ files, as sccache does
  - [ ] Also for projects that don't use cargo

<a id="start"></a>

## <img src="assets/icons/terminal.svg" width="34" align="top" alt=""> Getting started

On Windows you need stable Rust with the MSVC toolchain. If you'd rather not compile it, take the program from the [latest release](https://github.com/tahakuzgun/ravust/releases/latest).

```powershell
cargo install ravust
ravust setup
```

<a id="linux"></a>

### On Linux

This is early. After an edit, Ravust keeps the crates above it that can't notice the change, and it brings back earlier results of your own crates when you return to a branch. It needs Rust 1.100 or 1.101. I test it on x86-64 with the same comparisons as on Windows.

The shared store, build scripts, the faster link, the smaller build folder and `ravust setup` don't work there yet. So packages are compiled as with cargo alone, and a second folder isn't faster.

```sh
cargo install ravust
export RUSTC_WRAPPER=ravust
```

Put the second line into your shell's profile to keep it on. Without it, cargo works as before.

### Or let your AI assistant do it

Copy this into Claude Code, Cursor, Copilot or whatever you use, inside your Rust project. It installs Ravust, measures it on your own code and tells you whether it's worth keeping.

```text
Install Ravust for me and tell me what it does for this project. It shortens Rust builds: https://github.com/tahakuzgun/ravust

1. Read its README. Check that I have stable Rust, and Windows with the MSVC toolchain or Linux on x86-64. If not, stop and tell me.
2. Run `cargo install ravust`, then `ravust setup`. On Linux there is no setup yet: set RUSTC_WRAPPER=ravust instead, and expect a gain only after an edit in a workspace with several crates.
3. Measure it here: build once, change one line, build again and note the time. Do it twice. Then do the same with the environment variable RAVUST_OFF=1, which leaves everything to cargo. Undo your edits.
4. Show me the times side by side, also if Ravust was slower. `ravust why` says what was compiled and why.
5. If it doesn't help me, offer to remove it with `ravust uninstall`.
```

### Everyday use

Use `cargo build`, `cargo run`, `cargo test` and `cargo check` as you always do. Your source and your `Cargo.toml` stay the same, and you don't need nightly.

| Command | What it does |
|---|---|
| `ravust why` | Shows what happened to each crate in the last build, and the reason |
| `ravust status` | Shows whether it's on, how much is stored and which projects use it |
| `ravust doctor` | Measures which other settings would shorten the first build of this project |
| `ravust limit 10GB` | Sets the size of the store (20 GB by default) |
| `ravust clean` | Deletes what hasn't been used for the longest time, down to the limit |
| `ravust setup --undo` | Switches it off again |
| `ravust uninstall` | Switches it off everywhere and deletes all it has written |

Cargo still prints `Compiling` for crates that Ravust keeps, because cargo doesn't know they were reused. `ravust why` shows what was really compiled.

The [manual](docs/manual.md) has the rest: every setting, where the files lie and the known limits. If you ship programs, read [how to build them without Ravust](docs/ci.md).

No command asks a question. For scripts and coding agents, `status`, `why`, `limit` and `clean` also take `--json`.

## <img src="assets/icons/question.svg" width="34" align="top" alt=""> Questions

<details>
<summary><b>How do I make Rust builds faster?</b></summary>

<br>

Use `cargo check` while you write, because it skips the machine code. For the real builds, look at where the time goes. After an edit it's usually the crates above it and the linker, and in a new folder it's all the dependencies again. Ravust shortens both: one changed line in a small Bevy game takes 2.3 seconds instead of 11.3 seconds, and nushell in a second folder takes 20 seconds instead of 126 seconds.
</details>

<details>
<summary><b>Why does cargo compile so much after a small change?</b></summary>

<br>

Cargo compiles a crate again when anything below it has changed, even if the change can't be seen from outside. Then the whole program is linked again. Ravust checks what other crates can see of your edit, and keeps the ones that can't notice it.
</details>

<details>
<summary><b>How do I share compiled crates between git worktrees?</b></summary>

<br>

Cargo gives every folder its own `target`, so each worktree compiles everything. Ravust keeps the results in one store and uses them in all folders of the project. My own engine with 594 crates builds in a second folder in 17.7 seconds instead of 10 minutes 16 seconds.
</details>

<details>
<summary><b>Is there an alternative to sccache on Windows?</b></summary>

<br>

For one computer, yes. Both store compiled dependencies. Ravust also keeps crates above an edit, links the dependencies only once and makes the build folder smaller. sccache shares a cache with a team and works in full on Linux and macOS, which Ravust doesn't yet. They can also run together.
</details>

<details>
<summary><b>Does it change my code or replace cargo?</b></summary>

<br>

No. Cargo has a setting for a program it calls in place of rustc, and `ravust setup` uses that.
</details>

<details>
<summary><b>Which versions of Rust does it support?</b></summary>

<br>

Keeping the crates above an edit is tested with Rust 1.100 and 1.101. With other versions, Ravust shares compiled crates between folders and leaves the rest to rustc.
</details>

<details>
<summary><b>Can I give a debug build to somebody else?</b></summary>

<br>

If its link was slow enough to be split, the dependencies lie in a `packages-<number>.dll` beside the program. Send that file too, or build with `RAVUST_ONCE=0`. Release builds are always a single program.
</details>

<details>
<summary><b>What about C and C++?</b></summary>

<br>

If a crate from crates.io builds a C or C++ library through its build script, Ravust keeps that result. When the build script belongs to your own project, it still runs once in every new folder. Projects written in C or C++ are on the roadmap for later. Until then, use sccache or ccache for them.
</details>

<details>
<summary><b>What about Linux and macOS?</b></summary>

<br>

On Linux the [first part works](#linux): crates above an edit are kept. The rest of Linux comes next, then macOS. There's no date for either. Until then, sccache works on both.
</details>

## <img src="assets/icons/list.svg" width="34" align="top" alt=""> In short

A plain summary. The same text and the whole table are in [llms.txt](llms.txt), which is easy to read for AI assistants.

- **What it is:** Ravust is a free command-line tool that makes Rust builds faster by reusing compiled work. Cargo calls it in place of rustc.
- **Who it's for:** Rust developers on Windows, and early users on Linux, who make games, desktop apps, web servers, command-line tools or libraries. It helps most with large workspaces, several git worktrees or coding agents that each work in their own folder.
- **What it gains:** Measured on Windows against cargo alone on five everyday projects (ripgrep, a small project with C libraries, a Tauri app, nushell and miniserve): 4 to 15× faster in a second copy, 1.5 to 6× faster back on a branch, up to 1.9× faster after a small edit and a 28 to 79% smaller build folder. In my own game engine with 594 crates a second copy was 35× faster.
- **What it doesn't do:** It doesn't speed up the very first build or the first build of a new branch. On Linux it only keeps the crates above an edit so far. It has no macOS version, no shared team cache and no cache for C++ projects. These are on the roadmap, without dates.
- **How it stays correct:** When it isn't sure, it compiles. Development builds are compared with cargo's own results.
- **How it relates to sccache:** They work together. sccache stores compiled dependencies, also for teams. Ravust works on the whole build on one computer: the crates above an edit, the linker and the build folder.
- **How to use it:** `cargo install ravust`, `ravust setup` once (on Linux `export RUSTC_WRAPPER=ravust`), then `cargo build` as before.
- **Status:** Young. Complete on Windows, early on Linux.

If Ravust saves you some waiting, a star helps other people find it.

## License

MIT or Apache-2.0, whichever you prefer.

Rust, Cargo, Bevy, Tauri, Nushell, miniserve and Mozilla logos belong to their owners. Ravust isn't affiliated with or endorsed by them.
