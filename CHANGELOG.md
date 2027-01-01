# Changelog

Changes that matter to people who use Ravust. A fault that could make a wrong program is always listed first, with the edits that could trigger it.

## 0.1.2 (1 January 2027)

The first five points can leave old code in a program. If you use 0.1.0 or 0.1.1, please update.

- A program could keep an old library that one of its crates names by its path, as `#pragma comment(lib, "C:/x/extra.lib")` does, when only that library changed. Such a program is always linked again now ([#6](https://github.com/tahakuzgun/ravust/issues/6)).
- An edit could leave old code in the crates above when a macro has the name of a well-known one, such as `event!`, `Builder` or `instrument`, and does something else. It happened when the macro came through `use other::*` or `#[macro_use]`, or from a crate of your own that has the name of a well-known crate (#5).
- The same could happen after a call such as `other::m!` in a crate that has its own `macro_rules! m` (#5).
- A build for another target than Windows with Microsoft's tools could keep old code. After an edit inside a generic or `#[inline]` function, a crate above it could keep its copy of the old function. It happened with `--target` for Linux, Android, embedded devices or `x86_64-pc-windows-gnu`, and with a GNU toolchain. Ordinary Windows builds and WebAssembly weren't affected. The crates above an edit are compiled now for such targets. If you built for one with 0.1.0 or 0.1.1, run `cargo clean` once.
- A program could keep the code of an older C library. This happened when a tool replaced a `.lib` with one of the same size and kept the file's old time, as `robocopy` or `tar` do. In your own crates it took a library of more than 4 MB, in packages any library outside the project. The content counts now ([#36](https://github.com/tahakuzgun/ravust/issues/36)).
- Ravust runs on Linux in a first part: after an edit it keeps the crates above that can't notice it, and it brings back earlier results of your own crates. The shared store, build scripts, the faster link, the smaller build folder and `ravust setup` don't work there yet, so you switch it on with `RUSTC_WRAPPER=ravust` ([how](README.md#linux), [#16](https://github.com/tahakuzgun/ravust/issues/16)).
- Naming another crate with `-p` no longer compiles crates again ([#33](https://github.com/tahakuzgun/ravust/issues/33)). Cargo sets `CARGO_PRIMARY_PACKAGE` for the crates you name, and the tool took that for a change. A crate that reads the variable, itself or in a macro, is still compiled again.
- A build no longer waits forever when another one hangs. Builds that want the same crate wait for the one that is making it. After ten minutes a build now compiles the crate itself, and `ravust why` says so.
- From the second day on, a build could spend most of its time tidying the store. The store should be tidied once a day, but the time of the last tidying was never renewed, so every newly kept crate did it again, and all others waited for it ([#34](https://github.com/tahakuzgun/ravust/issues/34)).
- Old forms of programs no longer fill the target folder ([#29](https://github.com/tahakuzgun/ravust/issues/29)). Of each program, test and example the three that were compiled last stay, and every one from the last day. What Ravust kept for the others goes too.
- Target folders are compressed only while nobody builds ([#35](https://github.com/tahakuzgun/ravust/issues/35)). The work waited 15 minutes for a quiet moment and then began anyway, and a build in another folder did not end it. On a computer that builds without a break it took more of the drive than the builds. Without a quiet moment the folder stays as it is now, and the drive serves this work last.
- Tidying the store no longer runs for hours ([#25](https://github.com/tahakuzgun/ravust/issues/25)). It began again from the start whenever a build had kept something new meanwhile, and with many target folders one round alone took long. One run now works for about five minutes, the next one goes on where it stopped, and after a long run there is a rest of up to half an hour.
- On Windows, a link that fails now always says which file it was for and how the linker ended. When the linker ends without a word, it is called once more before the build fails ([#30](https://github.com/tahakuzgun/ravust/issues/30)).
- Two computers of your own can take compiled packages from each other through a shared folder ([#18](https://github.com/tahakuzgun/ravust/issues/18)). It is off unless you set `RAVUST_SHARED` on both. Whoever can write to that folder can change your programs. [How it works](docs/first-build.md#one-folder-for-two-computers).

### Known limits

- After a build that ended early, the next one can stop with `E0463` or `E0460` when Ravust was switched off or its store was emptied in between ([#57](https://github.com/tahakuzgun/ravust/issues/57)). It concerns packages that include code from their build script, and with `RAVUST_SHARED` any package when Ravust is taken out. rustc refuses such a mix, so no wrong program comes out of it. Build once more.

## 0.1.1 (27 December 2026)

- A program could crash at its start with `0xc0000005`, before `main`. It happened when your own crate called `LoadLibraryExW`, `GetStdHandle`, `WriteFile`, `FatalAppExitW` or `ExitProcess` through a package such as `windows-sys` and the packages were linked into a file of their own. With 0.1.0, `RAVUST_ONCE=0` avoids it ([#26](https://github.com/tahakuzgun/ravust/issues/26)).
- The zip on GitHub is now built and attested there, so you can check which commit it came from.

## 0.1.0 (26 December 2026)

The first version. It runs on Windows with the MSVC toolchain and stable Rust.

### What it does

- After an edit, keeps the crates above when they can't notice the change, and links the program again. Changes inside functions, comments and private items usually qualify.
- When the body of a generic or `#[inline]` function changes, compiles only the crates that contain its code.
- Links the dependencies of a large debug program once, while nobody is building. After an edit only your own part is linked. For smaller programs it lets Microsoft's linker change the last one in place.
- Writes moved line numbers into the finished machine code, so many crates above a new line aren't compiled again.
- Compresses the build folder while nobody is building.
- Shares compiled crates, build script results and procedural macros between all projects, folders and git worktrees of a user. This covers debug and release builds.
- Puts back earlier results when you return to a branch or undo an edit.
- Compresses what it keeps and deletes the results that weren't used for the longest time. The limit is 20 GB unless you set another.
- Works in front of sccache. `ravust setup` finds it and passes on what Ravust doesn't keep itself.
- `ravust why` tells you what happened to each crate and the reason. `why`, `status`, `limit` and `clean` print JSON with `--json`.
- `ravust setup --undo` puts cargo's settings file back as it was. `ravust uninstall` also deletes everything Ravust has written, except the program itself.

### Known limits

- The very first build on a computer doesn't get faster.
- Crates above an edit are kept only with Rust 1.100 and 1.101. With another version rustc compiles them. The shared store works either way.
- A change to a public signature, type, constant or macro still compiles everything above it. That build takes slightly longer than with cargo alone.
- In a release build, an edit compiles the same crates as before. A program with LTO isn't kept.
- Crates of the type `cdylib` or `dylib` are always compiled.
- After you add lines above a generic function, a crate that's compiled later can show the old line numbers for it, until the next change that compiles the library's dependents.
- A debugger may refuse to show the source of a changed file when you step into it from a crate that was kept, because the crate still names the old version.
- `cargo doc` can show an old comment for an item that another crate re-exports.

### Numbers

Seven projects in eleven situations, with cargo, with sccache and with Ravust, are in the [table of the README](README.md#results). I measured them on 26 December 2026 on an Intel i5-12400F with Rust 1.101.
