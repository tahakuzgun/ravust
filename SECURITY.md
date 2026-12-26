# Security

Ravust sits between cargo and rustc, so a fault in it can end up in your program. I treat these as the most serious faults, in this order:

1. **A wrong program.** Ravust reuses something it shouldn't, and the program differs from what rustc would have made. This comes before everything else, even if nobody can attack anything with it.
2. **Someone else's code in your program.** Another user, project or build job can place a result in your store that your build then uses.
3. **Files outside its own folders.** Ravust deletes, overwrites or reveals something it has no business with.

## How to report

**A wrong program that nobody could exploit:** use the public [wrong program form](https://github.com/tahakuzgun/ravust/issues/new?template=wrong-program.yml). Others may have the same problem and should see it.

**Anything that could be used against people:** report it privately through [GitHub's security form](https://github.com/tahakuzgun/ravust/security/advisories/new). If you can't tell which one it is, choose the private form.

A report helps most with the version of Ravust and Rust, what you changed between the last good build and the wrong one, and the output of `ravust why` from before you build again. The form has the exact commands.

I work alone and can't promise a time for an answer. When a wrong program is confirmed, I'll:

- stop other work until it's fixed,
- add a test that fails without the fix,
- yank the affected versions from crates.io if the fault can hit ordinary projects,
- describe in the changelog which edits were affected, so you can tell whether you need to build again.

Only the newest version gets fixes.

## If you think you have a wrong program right now

```powershell
ravust why                    # save this first, the next build replaces it
ravust setup --undo           # cargo calls rustc directly again
ravust clean --all            # empty the store
cargo clean                   # in the project
cargo build
```

If you ship programs to others, build the ones you ship without Ravust. [docs/ci.md](docs/ci.md) shows how.

## What Ravust trusts

- **The store.** It's in `%LOCALAPPDATA%\ravust\store`, and whoever can write there can change your programs. The same goes for cargo's own folder of downloaded packages. Don't share a store between people or build jobs that don't trust each other.
- **Size and time of files in one folder.** If a source file changes while its size and modification time stay the same, Ravust doesn't see it. Cargo by default doesn't either.
- **What macros and build scripts tell cargo.** A procedural macro can read a file, the clock or the network without telling anyone. Ravust looks at the files such a macro is likely to read, and it can't catch everything. [docs/why-it-is-correct.md](docs/why-it-is-correct.md) has the full list.

## What Ravust does on your computer

It doesn't use the network and sends nothing anywhere.

After a build it starts a copy of itself from `%TEMP%`, without a window and with the lowest priority. That process compresses new results and deletes old ones, then ends. In target folders, Ravust also stands in for the build scripts of packages: `build-script-build.exe` there is a copy of Ravust that starts the real script beside it.

The store holds compiled code, command lines, some variables that start with `CARGO` or `RUST`, and whatever build scripts wrote. If a build script writes a secret into its output, that secret is in the store as well. `ravust uninstall` deletes all of it.
