# The first build: what is taken from the store, and why that is right

A new project, checkout or worktree has an empty target folder, and cargo compiles every dependency again, although some
other folder on the same machine holds the same result. `ravust` keeps these results in one folder of the user
(`%LOCALAPPDATA%\ravust\store`, or what `RAVUST_COLD_DIR` names) and puts them into the next target folder.

Packages from a registry take part, folders that `RAVUST_COLD_PACKAGES` names (a vendor folder), and the libraries and procedural
macros of the project itself (`RAVUST_COLD_OWN=no` leaves those out). Nothing is ever downloaded.

`cargo check` takes part as well. What it makes, metadata and messages, is kept apart from what a build makes: the call itself says which of
the two it is, and it stands in the key. Of the project a check keeps its programs and tests, too, because nothing is linked. Cargo gives the
files of a check another time after every call, so they are copied and never linked, and the content tells whether a file is still the same.
A crate with a source file in the output folder (`include!(concat!(env!("OUT_DIR"), ..))`) is checked again in another folder, and so is what
is above it: messages would show the file in the first folder. `cargo clippy` is not kept, it reads settings of its own.

## One file for all target folders

The library of a package is not copied: a target folder gets a second name (hard link) for the file in the store. So a second checkout
takes no space and no time for its dependencies. Cargo compares the newest file of a crate with those of the crates below; that is the
metadata beside the library, which is a copy with a time of its own. The library has one fixed time in all folders. If somebody writes
into it, the time changes, and the store throws its entry away. `cargo clean` and the store take away only their own name for the
file; the others keep it. The files that a build script made stay in the store for at least 60 days without use, because code can name their folder at run time
(`env!("OUT_DIR")`). Over the limit only those stay that a target folder still uses. If you delete the store by hand, such a program needs a new build. Where links are not possible (another drive), and with `RAVUST_COLD_COPY=1`, files are copied.

## A library that names its folder

`env!("CARGO_MANIFEST_DIR")` makes the project's folder a part of the library, so another checkout has to compile it. What is above it does
not have to be compiled when it cannot see the difference. So the new library is compared with the one of the other folder in the same way as
an edited one with the version before (`src/interface.rs`): the source of there counts as the same text with other words in place of
`env!`. When only the inside of functions differs, the metadata of the other folder stays, and with it everything above. A path in a constant, in an
inline or generic function or in a macro is an interface, and then all of it is compiled. So is a source that uses `file!`, `include!` or another name for `env!`,
and a crate that can reach a macro this tool does not know.

## How the store stays small

* The metadata of a library lies in the library too, so the entry keeps it once and notes where, with its hash.
* When no call has come for three seconds, `ravust tidy-store` makes new files smaller, in one of two ways. One run works for about five minutes, and the next one goes on where it stopped (`tests/limit.rs`). If a build starts, it waits
  before its next file. On a machine that never rests it goes on after 15 minutes.
  * The libraries of packages are links in target folders. Windows compresses them (`compact /exe:xpress16k`): size, times, content and links
    stay, so the target folders become small with them. Readers and deletions are not stopped meanwhile.
  * The libraries of the project are written anew for every checkout, with the names of its files. They are packed by what is in them
    (`src/cold/squeeze.rs`): every type of the debug information once, and equal things together, column by column. A library is
    replaced only after unpacking has given the same bytes, and a hash is compared every time it is read. A damaged one is compiled again.
  * A package that no target folder has as a link, and that was not used for a day, is packed in the same way. The next checkout that
    needs it unpacks it once, and from then on there are links again.
* The target folder itself becomes small in the same way (`src/cold/thin.rs`): libraries, metadata, objects, debug information and rustc's
  notes for the next edit, also those that the store has nothing of. Not taken are programs and what the linker
  changes in place. It ends as soon as a cargo starts, and a file that is half done stays as it was. On a drive that cannot do it nothing happens. `ravust status` says how much
  room it saves, `RAVUST_SMALL_TARGET=0` switches it off. A file that somebody opens for writing is unpacked by Windows first.
* Debug information of the macros and build scripts of packages (`.pdb`) leaves the folder, as in every second folder, where it never was. miniserve after two versions: 730 MB of its own instead of
  941, before the scripts were added; cargo alone 4428.
* Packages of another branch leave the folder (`src/cold/old.rs`) when nothing of the project above them was compiled for three days. Cargo's own notes say what is above what (since cargo 1.100).
  What the store cannot give back whole stays, and what is below a build script, because the script would run again. In miniserve after a change of version 228 of 620 units are such: 672 MB of
  libraries, 182 as Windows compresses them, and about half of that packed in the store, where nobody has a link to them any more. The way back asks for them and compiles nothing (`tests/old.rs`).
* Then what no call leads to any more is deleted, and the longest unused entries until the store is a fifth below its limit. The
  limit counts bytes on the disk. During one long build the store can pass it.
* The debug information (`.pdb`) of macros and build scripts is not kept. In a second checkout cargo builds nothing again for want of it
  and says nothing; when a build script panics there, the message still has file and line, but the names in its backtrace are missing.
* An entry gets another name before its files go. Whoever is using it finds all files or none; none means that the crate is compiled.
* A power cut can leave a file of the right size with wrong content on the disk, in the store as in a target folder. The store
  notices a file that ends in zeros and was not kept so, and makes the entry again.

## The project's own crates

They are compiled where cargo wants them, with the project's real folder in messages and debug information, and the same
library serves every other checkout that holds the same files. What is compared is as below, with the project's folder and the folder
of the build output taken out of the command line, the variables and the names of files.

* Debug information names source files with their whole path. In a library that comes from another checkout these names are written anew
  (`src/debug_names.rs`), so a debugger and a backtrace show the files of the folder you are in.
* A crate can make its folder part of the program: `env!("CARGO_MANIFEST_DIR")`, or a macro that asks for it. The tool looks for the
  folder in the code, in constants and in the metadata. If it is there in any other place than the name of a source file, the
  result serves only the folder it was made in.
* If a crate can reach a macro that can open files, the files of the whole project count, because the macro may read them. Which macros
  can, and which files these are, stands in [why-it-is-correct.md](why-it-is-correct.md).
* After an edit nothing is copied into the store. It notes in which target folder the new library lies, with size and time
  (`src/cold/later.rs`). Another checkout that has the same source makes the entry then, if the files are still those. So a day of
  edits does not fill the store. A target folder that was deleted meanwhile takes its edits with it.
* rustc's own state for the next compilation is not kept. The first edit of a crate in a new checkout compiles that crate
  completely, later ones as usual.

## Programs and tests

A program is linked in every checkout, because it is large and holds everything below it. What is kept are the objects that rustc made
of its own source, and the linker's command (`src/cold/unit/program.rs`). They fit when the metadata of every library named with
`--extern` is the same, and everything else as for a library: rustc reads no more than that of a library when it compiles a program.
A file among the linker arguments (a manifest) counts by its content. A linker argument that could name a file in some other way
sends the program to rustc, and so does a failed link. Only the first build of a program in a folder is kept, not its edits.
Release builds are treated in the same way (`program::run`). With LTO the content of every library counts and the program is not kept.
`-C target-cpu=native` counts with the name of the processor.

`bench/cold/same.py` compares two whole builds: a second checkout from the store, and an ordinary build in the same folder.

| Project | Libraries | Other code or data | The program |
|---|---|---|---|
| ripgrep | 35 | 0 | the same code, byte for byte; the debug id differs |
| nushell | 576 | 1: nushell's build script writes the time into it | the same code; 29 bytes differ, build time and debug id |

## A compiled dependency

A library, a procedural macro or the program of a build script is taken from the store when all of this is the same:

* the compiler: the names, sizes and times of `rustc` and of its main library, whose name contains a hash of its own;
* the command line, without the names of the target folder;
* the working directory, which for a dependency is its own source folder;
* the content of every library or macro named with `--extern`. A library's metadata contains the hash of each library below
  it, so everything below is covered for a crate that is only compiled. What is linked (a macro, a build script) takes machine
  code from all libraries below, so there the content of every one of them counts;
* all `CARGO*` and `RUST*` variables, except a short list that cannot matter (jobs, target folder, network, colours), and the
  variables of Microsoft's linker;
* the variables and files that rustc says the source has read (`env!`, `include_str!`, modules). For files size and time are
  compared first, as cargo does, and the content when those differ;
* for what is linked, the linker found on the machine;
* for a library from outside the project (`-L native=`), the names, sizes and times of the libraries in that folder.

Macros and build scripts with a linker of their own (other than `rust-lld`) or with files among the linker arguments, and all
calls with profiles, coverage, `-Z` options, a target from a JSON file or an unusual
`--emit` go to rustc.

## The run of a build script

Many build scripts are quick; a few compile C libraries for minutes. `ravust` lies where cargo expects the script and starts the
real one beside it. A result is taken from the store when all of this is the same: the script (by the entry it came from), its
folder (and what is in it, unless cargo has unpacked it from a registry), every environment variable except a list of ones that change with each window or build, the C compiler, the tools that
build scripts start by name (`cmake`, `nasm`, `perl`, ...), and the content of the files outside its folder that it asks cargo to
watch.

The script writes into a folder of the store, not into the target folder, and the files are copied. rustc then sees the name of
that folder as `OUT_DIR`. Without this, a crate that includes generated code contains the name of your target folder, and it and
everything above it would be another crate in every project.

When only the environment is another one (a new terminal has set a variable), the script runs, and what it has made is compared with its earlier
results, file by file, with the names of the two store folders taken as one. When all is the same, the earlier folder stays the one that
rustc is told, and nothing above is compiled. So such a variable costs the run of the script, as with cargo alone, and no more. A script that
compiles a C library is run as well, which can take minutes; the compiler's objects are the same only when it writes no time into them (the
`cc` crate asks for that).

Some scripts need the files of another one: libgit2 is compiled against the zlib that another script has built, and cargo
passes on where that lies (`DEP_Z_INCLUDE`). That is another folder in every project. The script gets the name of the kept copy
instead, and cargo is told this project's folder. If the lower script cannot be shared, the upper one is not either.

A result is not shared when the script

* writes above its output folder or into its own package,
* can ask for the target folder (`CARGO_TARGET_DIR` is set, and the script's program holds that name),
* asks cargo to watch a folder outside its own, or a file that does not exist,
* tells cargo to look for libraries outside its own folders, other packages and the C compiler.

It then runs again in the real folder, now and every time.

## What is different from an ordinary build

* The name of the first target folder can stand in debug information as the origin of an object file, and the name of the store
  folder stands where an ordinary build has the name of your `OUT_DIR`. Two ordinary builds in two folders differ in the same
  places. `bench/cold/audit.py` compares the files of a target folder made with the store with those of an ordinary build.
* With incremental compilation rustc draws a name for each run and writes it into the names of the object files. Two ordinary
  builds differ there. The check mode (`RAVUST_COLD_VERIFY=1`: compile everything again and compare) leaves that name out.
* A build script that uses something it does not tell cargo about (the clock, the network, a program not in the list above, the
  registry of Windows) is run once and not again in the next project. Cargo has the same limit inside one target folder.
* The store is not a safe place for results from people you do not trust. Everybody who can write to it can change your programs.
  It lies in your own profile, like cargo's folder of packages.

## One folder for two computers

`RAVUST_SHARED=<folder>` lets two computers of one person take packages from each other. Set it on both, to a folder that both can write to, such
as a network share. Make the folder yourself: Ravust never does, or it would fill another drive when the share is missing. Without the setting nothing changes.

* A build asks its own store first, then the shared folder, and compiles when neither has the package. What comes from there goes into the own store.
* What was compiled here is handed over after the build, in the background. A result is one file that appears by a rename, so nobody sees half of one.
* A result is taken only when the files it was made from have the same content here. Size and time don't count. Each file holds a hash of all
  that is in it, and a damaged one is left alone.
* No build waits for the folder. When it does not answer within a second, it isn't asked again for ten minutes.
* Windows and Linux never take each other's results, and neither do two versions of Rust.

**Whoever can write to that folder can change your programs.** The hash finds damage, not intent. Use it only for computers of your own.

Both computers have to give a package the same name and the same bytes. So the folders of cargo, rustup and the store become fixed words in the key
and, by `--remap-path-prefix`, in what rustc writes. A panic in a package then names `/ravust-cargo/registry/...` as its place, and a debugger has to be
told where that is. The setting counts for packages that a target folder doesn't have yet.
One that is already there keeps the names it has, also when cargo compiles it again, because the crates above it know it by them. That holds with `RAVUST_OFF`, too. Empty the target folder
to share all of its packages.

These stay on the computer that made them: your own crates, a result that still names a folder of it, build scripts and their runs, crates that take in a
file from their build script, procedural macros, and everything made for `target-cpu=native`. The crates above a macro are shared when the macro is on Ravust's list
of known ones, such as `serde_derive`. It counts by what it was made from, because a linker writes other bytes on each computer. Any other macro could read the name of
the user, so the crates above it stay too. A folder that a macro has turned into something else, a hash for example, can only be noticed when rustc says that
the variable was read.

Ravust deletes nothing in the shared folder yet. You can empty it at any time. On Linux the store is not switched on yet, so the setting does nothing there.

## What is measured

A first build in a second folder, while the store holds the first folder's results. Processor seconds of cargo and everything it started.
i5-12400F, 6 cores, 32 GB, 12 jobs, dev profile, 24 and 25 December 2026. Median of three rounds; `*` one round.

| Project | nothing | sccache 0.21 | ravust |
|---|---|---|---|
| nushell | 1075* | 629* | 84 |
| ripgrep | 45 | 26 | 4.6 |
| a game on Bevy 0.20 | 995* | 174* | 41 (two rounds) |
| small program with aws-lc-rs and git2 | 235 | 150* | 4.7* |

There are no seconds on the clock here on purpose. A virus scanner ran on that computer and held every new program back for five seconds
before its first start. That hits builds that make many programs, so it made cargo and sccache look slower than they are. These rows are
from before the last repairs of the tool, too. The times on the clock, without a scanner, are in the [table of the README](../README.md#results).
