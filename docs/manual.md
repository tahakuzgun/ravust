# Manual

Everything the [README](../README.md) leaves out: where the files lie, every setting, when a crate is kept, and the known limits.

## Begin

In PowerShell:

```
cargo install ravust
ravust setup
```

`ravust setup` switches it on for everything you build with cargo. `cargo build`, `cargo run`, `cargo test` and `cargo check` work as before; the first build of a project is an ordinary one.
`ravust setup --here`, typed in a project's folder, switches it on for that project only.

```
ravust why                 what happened to every crate in the last build of this project, and the reason
ravust status              is it on, and how much space does it take
ravust setup --undo        switch it off again
ravust uninstall           switch it off everywhere and delete all it has written; then `cargo uninstall ravust`
```

`uninstall` takes its line out of every `config.toml` where `setup` had put one, cleans every target folder that used the store, so that
cargo goes on there by itself, and deletes the store. If a build is running it says so, and you type it again afterwards. The copy of the
program that works after a build (`ravust-*` in your temp folder) can stay behind when it is busy at that moment; you may delete it.

Windows (`x86_64-pc-windows-msvc`) is supported in full, Linux on x86-64 in a first part. There `setup` and `uninstall` do nothing yet: `export RUSTC_WRAPPER=ravust`
switches it on for a shell. It keeps the crates above an edit and earlier states of your own crates, and hands everything else to rustc: no store, no
build scripts, no faster link, no smaller target folder. The rest of this page is about Windows.

Ravust works with stable Rust and needs no nightly option. After an edit it gains
with Rust 1.100 and 1.101; with other releases it only shares what was compiled between folders. Like Rust itself on Windows it needs
Microsoft's build tools.

## Where its files lie

| What | Where | Goes with |
|---|---|---|
| the program | cargo's folder of programs, `%USERPROFILE%\.cargo\bin\ravust.exe` | `cargo uninstall ravust` |
| one line that switches it on | `%USERPROFILE%\.cargo\config.toml`; with `--here` the project's `.cargo\config.toml` | `ravust setup --undo` |
| what is kept for all projects | `%LOCALAPPDATA%\ravust\store` | `ravust clean --all` |
| what is known about a project's crates | `.ravust` in its target folder | `cargo clean` |
| a copy of the program for the work after a build, and locks without content | `%TEMP%\ravust-*` | `ravust uninstall` |

## How often it helps

Every changed place in the history of three projects, applied alone, by `bench/history.py`. This is
an analysis of the sources, without building:

| Project | edits | dependents all kept, or only those that contain the changed code compiled |
|---|---|---|
| ripgrep | 477 | 68 % |
| nushell | 603 | 75 % |
| Bevy | 829 | 58 % |

## The first build

`ravust` also keeps what was compiled for all projects and checkouts of a user: dependencies, build scripts and their C libraries, and
your own crates. Programs are linked again from kept objects.

The very first build does not get faster. The [table of the README](../README.md#results) says how long everything takes.
See [first-build.md](first-build.md) for what is compared before anything is reused, and for the limits.

## If you already use sccache

Leave it where it is. `ravust setup` finds it, puts itself in front of it and says so; what `ravust` does not keep itself (an edited
program in a release build, for example) goes on to sccache as before. Dependencies are no longer handed to it, or both would keep the same
files. If sccache is gone or its server does not work, rustc is called without it, with one line a build. `ravust setup --undo` puts back
what was there. `ravust setup --alone` leaves sccache out until then. The same holds for any other wrapper.

If sccache is set by a variable (`RUSTC_WRAPPER`), cargo prefers that to every file and never calls `ravust`. `setup` then ends with
exit code 1 and tells you what to type, `status` says the same, and your variables stay as they are. `RUSTC_WORKSPACE_WRAPPER` may stay:
the crates of your project go to that program, dependencies come from the store.

## Room on the disk

The store of all projects lies in `%LOCALAPPDATA%\ravust\store` and stays below a limit, 20 GB unless you set another. A few seconds
after a build a process of the lowest priority compresses what is new and deletes what was not used for the longest time. Your own
crates become about thirty times smaller, because every type in the debug information is kept once instead of once an object; packages five
to six times.

```
ravust limit 10GB           set the limit; it stays set
ravust clean                delete down to the limit now
ravust clean --older 30d    delete what was not used for 30 days (also 12h, 2w)
ravust clean --all          delete everything in the store
```

The same process makes the next edits shorter: it prepares the link, and for crates that you edited in another folder of the project it makes the notes with
which rustc goes on after a change ([state-ahead.md](state-ahead.md)). Those take room in the new target folder, 444 MB for a large crate of nushell,
eight crates at most. It ends when you build there, and leaves the notes out on battery or when memory or room on the drive is short. It also compresses the files of
target folders where the drive can do that, only while nobody builds in any folder.

Each feature, flag or changed package gives a program another form, and cargo keeps them all. The same process takes the old ones out of the target folder.
Of each program, test and example the three that were compiled last stay, and every one that is less than a day old. What Ravust kept for a program goes with it, and
so does what it kept for a unit that is no longer in the folder. It leaves a folder alone while cargo works there, and a program that is running. If you need an old
form again, cargo compiles it. This needs cargo 1.100 or later. On Linux it does not start by itself yet, because the store it belongs to is off there.

`status` also lists every target folder that uses the store, how much it uses, and how much of that no other one does. What no folder
uses any more, because the project was deleted, goes after a month without use, also when there is room. When the drive has less than
2 GB left (`RAVUST_COLD_FREE_GB`), nothing new is kept.

`--dry-run` after `clean` only says what would go. Folders that were built keep working, because their libraries are files of their own
as soon as the store has given up its name for them.
The exception is a program that reads the files of a build script when it runs (`env!("OUT_DIR")`). Within 60 days of their last use such
files go only with `clean --all`, or when the store is over its limit and the target folder they were made for is gone. The program then
needs `cargo clean` and a new build.

### For scripts and agents

No command asks a question. `status`, `why`, `limit` and `clean` print one JSON object with `--json`. The exit code is 0 when it was
done, 1 when it did not work, and 2 when the command line is wrong; then nothing was changed. `RAVUST_COLD_GB=5` sets the limit for one
environment, `RAVUST_COLD_PACK=0` leaves the work after the build out, `RAVUST_COLD_PACK=later` leaves it to you (`ravust tidy-store <folder>`),
`RAVUST_SMALL_TARGET=0` leaves out only the compressing of target folders, `RAVUST_COLD_DIR` puts the store elsewhere.

## When dependents are kept

| Change in a library | Crates above it |
|---|---|
| body of an ordinary function or method | kept, linked again |
| private function, constant or type that no visible code names | kept |
| comment | kept, except crates that contain code from below it |
| `#[cfg(test)]` module | kept |
| body of a generic or `#[inline]` function, default method of a trait | only the crates that contain its code are recompiled |
| body of a `const` or `async` function, or one that returns `impl Trait` | recompiled |
| macro, public constant, type, signature | recompiled |
| build script output, included file, environment variable, compiler flag, feature | recompiled |
| anything that does not parse, an attribute or macro the tool does not know | recompiled |

"Kept" has two conditions. A crate that can reach a macro which starts programs is never kept, and one that can reach a macro which opens
files only while no file of the project changed that the macro could read.

Line numbers are part of the program: a panic prints them and a debugger uses them. If your change moves a generic or
inline function to another line, the crates above that contain it are recompiled.

## How it works

1. rustc writes two things for a library: machine code, and metadata for the crates above. Any change of the source gives
   new metadata, so cargo and rustc treat everything above as out of date.
2. `ravust` compiles the changed crate with rustc as usual. Then it compares the visible part of the source (see
   `src/interface.rs`) with the source the old metadata was made from. If it is the same, the new library gets the old
   metadata back. If only bodies of generic or inline functions differ, the new metadata goes out, and the tool looks into
   the objects of every crate above to see which ones contain that code.
3. For every crate above, all inputs are compared: command line, the variables of cargo and rustc and those its source reads, source
   files, build script output and the metadata of its dependencies. If it can reach a macro, more counts: see
   [why-it-is-correct.md](why-it-is-correct.md). If they are all the same, rustc is not started and the earlier output is put back.
4. For programs and tests it keeps the object files and the linker's command line. If only the machine code of a
   library changed, it runs the linker again with them.

This is for crates that cargo compiles incrementally. Everything else, crates from crates.io and release builds, comes from the store
of first builds: libraries, and the objects of programs. With LTO only libraries do; the program is then compiled in every folder.

## How it is tested

* `cargo test` builds a small workspace, makes one change after the other, and compares the output of the program with
  a build from nothing without the tool. The changes include generics, inline functions, macros, constants, build
  scripts, procedural macros and included files.
* `python bench/audit.py <project> --random 15 --chain 4` makes random edits in a real project. After every four builds
  with the tool it forces the ordinary build and compares the machine code of every crate. ripgrep, 120 edits: with
  `-Zshare-generics=n` all 15 comparisons gave the same bytes. With rustc's default 11 of 15 did. In the other 4 one
  function of the standard library that the edits themselves add was taken from another crate; everything else was the same.
* `python bench/audit_suite.py ripgrep 12` runs ripgrep's own 1155 tests on programs made by the tool and by rustc alone.
  After each of 12 random edits both gave the same results. (Two tests fail on this machine either way.)

## Known limits

Faults that are known and not repaired are in [open-faults.md](open-faults.md).

* For some seconds after a build a linker works on files of the target folder. `cargo clean` waits until it is ended. `cargo clean -p <crate>`, or a
  drive that is not NTFS, can show "file in use" in just these seconds; the second try works.
* If you add a private item above a generic function, a crate you compile later can show old line numbers for that
  function, until the next change that rebuilds the library's dependents. With `cargo check` the same holds
  for the note "function defined here" of an error, when lines above that function came or went.
* Dependents are kept only with compiler releases the tool was tested with, at present rustc 1.100 and 1.101. With any other,
  nightlies included, everything is recompiled as without it.
* For another target than Windows with Microsoft's tools (`--target x86_64-unknown-linux-gnu`, or a GNU toolchain), and on Linux for any target but Linux, the crates above an edit are compiled as without
  the tool, because it cannot read there which of them hold the changed code. `cargo check` keeps them.
* A crate that is kept still names the old version of a changed source file in its debug information, by checksum. A debugger
  that wants the exact file can refuse to show it when you step into a generic function of that file from the kept crate.
* A macro that has the name of a well-known one (`event!`, `Builder`, `instrument`) is taken for it when it comes through a star import from a crate that hands on others under
  a name given in its `Cargo.toml`, or when another macro wrote its definition. If it does something else, crates above can be kept that should not be.
* The order of functions that run before `main` inside one crate (`inventory`, `ctor`) can differ from one build to the next, as with cargo. After a change of branch in a folder that was filled from the
  store a library can be compiled as cargo does it with `CARGO_INCREMENTAL=0`, and then its order is another one than after an incremental build. Each function runs once, and the order between crates
  stays. `RAVUST_PLAIN=0` keeps to incremental builds.
* Crates that are at the same time a `cdylib` or `dylib` are always recompiled.
* A crate that is a `staticlib`, a `cdylib` and an `rlib` at once and exports nothing, as Tauri's template for phones makes it, gets no `.lib` and no
  `.dll` in a development build for Windows. Small files lie in their place, and whoever loads or links one gets an error that names the switch. Without this a small
  project writes 1 GB at every edit. As soon as the crate has a `#[no_mangle]` function both are made. `RAVUST_PHONE=1` makes them always.
* Programs of a development build whose link takes 0.7 s or more are linked in two parts on Windows: the packages once, while nobody builds, and after an edit only the
  project's own part. The second part is a file `packages-<number>.dll` beside the program and in the store, 0.2 GB for a game made with Bevy, and
  its `.pdb` 2.3 GB. Another program that packs a development build into an installer has to take the `.dll` along, or runs with `RAVUST_ONCE=0`. A program that is copied to another folder of the same computer finds it in the store, for at least 60 days after no target
  folder has it any more. On another computer the file has to come with the program; without it the program ends with a message that names the file and
  the exit code of Windows for a missing library. Both parts always lie at the same address in memory. The ordinary link stays for release builds,
  `cargo install`, `tauri build --debug`, other linkers, arguments the tool does not know (also in the variables `LINK` and `_LINK_`), and wherever the order of the linker
  decides what the program does: two libraries of C with the same function, or a function that the project writes itself although a package has it.
  `RAVUST_ONCE=0` turns it off, `RAVUST_ONCE=1` does it for small programs too, `RAVUST_ONCE=full` also keeps the types of the packages' variables
  for a debugger.
* A build script, or a macro this tool does not know, may read any variable. So with a new variable in the terminal scripts run again (what is
  above them stays when they make the same), and the project's own crates that can reach such a macro are compiled once more in a new folder.
  Variables that common terminals and coding agents set for each window are left out, unless the script names one. The number of a run on a
  build server counts. `ravust why` names the variable. If
  yours does not matter: `RAVUST_IGNORE_ENV=MY_WINDOW,MY_SHELL_*`. Name nothing there that a script or a macro reads, or you get its old answer.
* A macro crate that asks for the project's folder (`CARGO_MANIFEST_DIR`) keeps the crates that use it in their folder: a second
  checkout compiles those again. Tauri, `rust-embed`, `sqlx`, `askama` and `diesel_migrations` have such macros: they make
  code out of files in the folder. Macros that only look for `Cargo.toml` there, such as the ones of Bevy, are known and do not
  count.
* A crate that depends on one with a macro that can open files, such as `sqlx` or `askama`, is compiled again when any file of the
  project changed that is not the Rust source of another package. With a macro that starts programs, git for example, such crates are
  never reused. Most macros open no files, and the tool sees that in the macro itself.

## Licence

MIT or Apache-2.0, as you like.
