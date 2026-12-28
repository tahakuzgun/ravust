# Why a kept crate is the crate rustc would have made

The tool must answer "could rustc's output for this crate differ?" with yes whenever it might. This page lists what enters
a crate, where each part is checked, and what is taken on trust. The rules follow the sources of rustc 1.100 and 1.101
(`rustc_metadata`, `rustc_mir_transform::cross_crate_inline`, `rustc_codegen_ssa::back`).

## What a dependent reads from a library

A dependent reads only the metadata (`.rmeta`, or `lib.rmeta` inside the `.rlib`). For a function, the metadata holds the
signature. It holds the body only if the dependent may have to compile it: the function is generic over types or
constants, `const`, `#[inline]`, a closure or coroutine that a visible type contains, or a small function in a build that
is optimised and not incremental. The tool takes part only in incremental builds, so the last case does not occur.

So the body of a non-generic, non-const, non-async, non-inline function that does not return `impl Trait` cannot reach a
dependent, with these exceptions, which `src/interface.rs` looks for in the body:

* An `impl` block, module, `extern` block or `macro_rules!` inside the body is visible everywhere. The body counts. An
  exception are types declared in the body itself, with derives or impls of common standard traits.
* A macro call could expand to one of these. Calls of a list of known macros are fine unless the crate defines a macro
  with that name. For every other macro the call with all its tokens counts.
* An attribute that rustc does not define could rewrite the function. The function counts completely.

A private item cannot be reached unless visible code names it. The tool collects the names in the visible code of every
file. A private item counts if visible code of its own file names it, or if visible code elsewhere names it together with
its module, `super` or `crate`, or anywhere in the crate if there is a star import from inside the crate. Its own names then
count too. An item of the root file counts when visible code uses its name anywhere, because the root has several names (`crate`,
`extern crate self as x`, a bare name in old editions). A file that nobody declares as a module is taken for the root. A crate with
`include!` is treated as if it had a star import. A module whose name stands in a string literal (`#[serde(with = "module")]`) counts
completely. If visible code uses a macro that glues names together (`paste`), or a macro, derive or attribute that is neither defined in
the crate nor on the lists in `src/interface.rs`, every private item counts: what such a macro writes could name any of them.

An item is known by its text together with its module and `impl`. Two constants of the same text in two modules are two items, so an edit
that lets them change places is seen.

A new private item can take the place of what visible code meant before, for example of a name that came through a star. It
counts if the old visible code used that name anywhere. A new private method counts if any visible code names it.

A private import can change which trait method visible code calls, even if the code does not name it. An imported name
counts unless it is certainly not a trait: a type of the standard library or something in lower case from there, something its own crate
defines as a type, constant, function or module, or a name used in the same module where only a type can stand. (`Show` in `<S as
Show>::Out` is no such place.) The names in one `use { .. }` are judged one by one. A star and `Trait as _` in it always count, because they change what other
code means and have no name to look for.

An `impl` with `type X = impl Trait` counts with all its bodies, because they decide what `X` is.

## What the compiler says itself

The rules on text see more differences than there are: a comment on a type with a derive, the arguments of an unknown macro in a body, a
private function whose name also stands in visible code. When they find one, the compiler has the last word (`src/record.rs`).

In an incremental build rustc keeps `dep-graph.bin`: every question it asked about the source, a hash of the answer, and what it asked to
get there. The node "Metadata" names the answers the `.rmeta` was made from. rustc relies on that list itself: when nothing in it changed,
it takes its old metadata over. The tool keeps one hash an item of these answers beside the metadata, in the store too, and compares them
with those of the next compile. A crate above may stay when

* all answers are the same, but for those about places (`def_span`, `def_ident_span`, `source_span`) and the syntax tree (`hir_owner`,
  `lower_to_hir`, `hir_crate_items`, `resolutions`, `hir_attr_map`), or
* the ones that differ are about private items, and no answer about anything else leads to them, followed through all questions that are
  not in the metadata themselves. Private is what the answer to `visibility` says, for an item of a module, or a function or constant of
  an `impl`. An `impl` counts everywhere, wherever it stands. Lists of the whole crate have to be the same.

A `use` that came or went is no difference. Two answers are not compared: `params_in_repr` has no hash and follows from two others, and
`mir_keys` lists all bodies, each of which is asked for by itself.

No answer shows the text of an exported macro. So the record decides nothing in a crate that has one which another macro wrote: every public
macro in the metadata has to stand in the source under its name.

What no answer shows is left to the text (`Shown::compare_recorded`): the text of macros, `pub use`, private names beside a star that leads
out, every attribute that is not a comment, a lint or the argument of a known derive, places a constant could ask for, and lines that moved.

The file is read only for the one release whose list of questions is in the source, only if its counts at the end fit, and only from the
session folder whose name ends with the hash in the metadata, so a session that did not end is never read. In any other case the text
decides alone. Libraries of macros have no record: another one compiles all its users.

The record also finds what the text cannot see. A macro of another crate in a body nobody sees can write an `impl` there, which everybody
sees. When it named a private constant, a changed constant gave a wrong program up to version 18 of the rules. Now, if such a macro is
there and something changed that an `impl` in a body says or rests on, everything above is compiled. Without a record it is enough that any
private item changed.

## Symbols

Dependents call functions by symbol. In a build without optimisation rustc also lets a dependent use generic code that the
library has compiled for itself (`share-generics`). If the library stops using such a function, its new objects no longer
contain it, while the kept metadata still promises it. The tool keeps the library as it was when the metadata was made.
When it links, it takes the missing functions from there. Their source is visible code, and that has not changed.

## Line numbers

Metadata refers to source text by position. If visible code moves, dependents that contain it would report old lines. The
tool compares the position of every token of visible code. For a piece that moved, it searches the line tables, inline
records and panic locations of all other crates for the old lines. The crates that have one are compiled again (next
section). If none is found, the new metadata goes out all the same when the next section allows it, so that a crate compiled
later sees the new lines. Without debug information a number from `line!()` cannot be found, so then every move means recompiling.

A constant is worked out by the compiler, and only its value reaches a dependent. No table shows where a value comes from. So the place of
`line!()` and `column!()` in a constant is part of the interface, and so is the place of every other macro call there if a macro of the
crate asks for lines or if a macro is not known. If visible code uses `Location::caller`, the place counts of every constant, `const`
function, array length and value among the arguments of a type in which something could be called. Only a call or a macro can ask where it
stands. So `3`, `&[1, 2]`, `S { a: OTHER }` and the type `[Entity]` have no place, and a comment above them changes nothing. Numbers,
names, tuples, arrays, struct literals, references to these, casts, and operators between numbers are certain not to call. Everything
else counts as a call: an operator between names, an index, a field, `&NAME`, a tuple struct, a closure. (`values_that_hold_their_place` in
`tests/above.rs`. Its case `N<{ here() }>`, a value among the arguments of a type, gave a wrong program up to version 16 of the rules.) The spaces between the arguments of a macro count, because `stringify!` shows them. A source file that is taken in as
text (`include_str!("x.rs")`) counts letter by letter.

## Compiling only the crates that contain a changed function

The body of a generic function, an `#[inline]` function or a default method reaches exactly the crates that compile it for
themselves. When only such bodies change, or visible code moves, the new metadata goes out. A dependent stays if all of
this holds:

* No line of the changed functions stands in its line tables. Without optimisation every function leaves its lines there.
  A crate that is optimised, or has no debug information, always counts as a user, because it can fold a small function
  away without a trace.
* It does not link against generic code that the new library no longer holds, and does not lend such code to others.
* The numbers of the definitions are the same. Metadata refers to an item of another crate by its number, and rustc writes
  the table of all of them into the file. The two tables must be equal byte for byte. With 1.101 a second list follows, of the
  definitions that rustc makes late. It must name the same ones with the same numbers.
* Exported macros have not moved, not even by a byte, the source files have the same order in the metadata, and no macro
  makes an exported macro. Metadata of a dependent points into the text of a macro by file number and position.

The debug information is read in Microsoft's format (CodeView) and, in objects for Linux that are made on Linux, in DWARF (`src/dwarf.rs`). There the lines
stand in the line tables and beside each function, variable and inlined call, and the name of a file is put together from its folder and the folder
of the compiler. What is in another form (compressed, partly in a file of its own, a table that belongs to nothing) counts as not known, and the
crate is compiled. A library for any other target is never kept above an edit (`tests/other_targets.rs`).

On Linux rustc makes each program and each macro of the project itself. New line numbers are not written into finished code there: who holds a line that moved is
compiled.

What a macro for Linux asks the system for doesn't say whether it can open a file: Rust's library reads the macro's own file for a backtrace, so every macro
asks for `open64`. There Ravust reads all of the macro's code (`src/calls.rs`) and follows who leads to a function of the system that isn't known to be harmless.
When only the backtrace and the random numbers of Rust's library do, the macro can only compute. It counts as one that can read everything when any other code
leads there, when such a function is found through a table in the data, when it goes into the system without the C library, when its names were removed, for any
processor but x86-64, and for everything else that isn't as expected.

Excluded are `const` and `async` functions, functions that return `impl Trait`, `#[inline(always)]`, and functions with an
unknown attribute. The compiler evaluates them, or a type depends on them, or they are copied without a function of their
own. Optimised builds are excluded as a whole.

A dependent that stays has the hash of the old version in its metadata. rustc would refuse the two together, so the tool
writes the new hash in its place. This is a statement that both versions are the same for this crate, and the list
above is the reason. The metadata then gets another hash of its own as well, made of its first one and those of all crates below. rustc's
incremental state takes the hash of a library for the hash of all it says, but the place of a name that it only hands on
(`pub use base::*`) is read in the crate below. With the hash of before, a program above took old answers for new ones, and
rustc, which checks one in 32 of them, stopped with "unstable fingerprints" (`tests/state_above.rs`, where it checks all). The table and the hash are read only in the one metadata format the tool knows; with any other it
rebuilds.

A crate that has to follow gets a mark on disk, which goes away only after it was compiled. An interrupted build or an error
in between therefore does not lose it.

## The key of a kept crate

A crate is kept only if all of these are the same as when it was compiled: the command line, the compiler file, the working
directory, all `CARGO*`, `RUST*` and `CLIPPY*` variables, the variables and files in rustc's dep-info, the build
script's output folder, the folders of native libraries, and the identity of every direct dependency. The identity is a
hash of the metadata for a library, and the file for a procedural macro. Indirect dependencies are covered, because a
library's metadata contains the hash of each of its dependencies. For a crate that can reach a macro which is not on the list of
harmless ones, all other variables count as well, and the files told below ("Taken on trust"). Those in which `cmd`, PowerShell and Git
Bash differ (`PATH`, `HOME`, `LANG` and others, `OF_THE_SHELL` in `src/beside.rs`) count in the same folder only when a macro or the source
holds the name.

`CARGO_PRIMARY_PACKAGE`, which cargo sets for the crates named with `-p`, counts less. rustc has the name only in the list from which it
[proposes one](https://github.com/rust-lang/rust/blob/main/compiler/rustc_builtin_macros/src/env.rs) for a misspelt variable. A source that reads it (`option_env!`) has it in
the dep-info. For macros it counts like the variables of a shell, and also when a macro can go through all variables (`GetEnvironmentStringsW` in its
import table). Clippy [asks for it](https://github.com/rust-lang/rust/blob/main/src/tools/clippy/src/driver.rs) with `--no-deps`, so there, and for every other program in the compiler's place, it counts always.
Not noticed: a macro that puts this name together at run time, or gets it from a `macro_rules!` of another crate (`paste!` with `env!` in it), because then the name stands
neither in the macro nor in the source of the crate.

A source file that was saved while rustc ran makes the result unusable for later, because nobody knows which version the
compiler read.

## Linking in place

For builds without optimisation the tool lets `link.exe` change the program of the last build (`/INCREMENTAL`) instead of
making it from nothing. The program does the same but is not the same file: it has gaps between functions and keeps
unused ones. It is meant for development only. Programs with sections of their own are always linked from nothing, because
a table collected in such a section (`linkme`) must not have gaps. If the linker refuses or fails, an ordinary link follows.
`RAVUST_NO_INPLACE=1` switches it off.

The linker has to know which objects are the ones of last time. It goes by the time in the head of an object, and rustc writes 0
there. The tool writes a value made from the whole content of the object (32 bits of a BLAKE3 hash), so another content has another
time; Microsoft's own compiler writes the clock in seconds. An object with 0 in it counts as changed as soon as its library is
newer. rustc also puts a new random word into the names of a library's objects in every run; the tool replaces it with zeros.
Nothing else in the library is touched. `tests/link.rs` patches a program again and again and compares its answers and the lines in
its backtraces with a program built without the tool.

While the linker works there is a file `busy` beside the program. If a build is cut off, the file stays, and the next link starts
from nothing.

When functions come and go, rustc cuts a crate into other objects. The linker starts from nothing when the list of objects gets longer or
shorter, so it always gets the same row of names, some of them with an object without code (`src/slots.rs`). The program holds the same
functions; only the names of the objects in the debugger's list of modules are others.

## Going back

After a change of branch, or when an edit is taken back, the tool puts back what it built then (`src/versions.rs`). A crate's earlier
state is used only if all of this is the same again:

* everything in the list above: call, compiler, variables, sources, generated files, identity of the direct dependencies,
* for every crate of the project below it, also the indirect ones, the hash of the metadata. The identity alone is not enough: a crate
  whose generic code changed keeps its identity, and only the crates that contain this code are compiled,
* for a crate that can reach a macro that may read any file: the content of all these files,
* for a macro: the content of everything it is linked from. It comes back as the same file, so that its users can stay.

A crate that comes back can have other metadata than the state that lay there before. Then every crate above needs an earlier state that
fits exactly, or it is compiled. Programs are linked again from their kept objects.

## Builds that are stopped

A build can end at any moment, and then the files and notes of a crate belong to different states. So a mark (`open`) lies in the crate's
folder as long as a call works there. Whoever finds the mark of an earlier call uses nothing of the folder and compiles the crate.

## Compiler versions

All of this follows from how rustc works inside. Dependents are kept only if the metadata names a release that
`tests/same_program.rs` passed with (`TESTED` in `src/meta.rs`).

## Taken on trust

* A procedural macro may read files without telling cargo. A macro is a DLL, and its import table names every function of Windows that it
  can call. Each function of Rust's library that touches a file needs `GetFullPathNameW`. If the table holds nothing but names known to be
  harmless, the macro reads no file, and only variables count. An unknown name, or a table that cannot be read, means that it can read.
  A macro that finds a function by a name put together at run time is not noticed. With `+crt-static` the C library lies in every macro
  and brings its own names for opening files, so there C code in a macro that opens a file is not noticed either.
* For a crate that can reach a macro that can read, directly or through another crate, and whether it calls it or not, every file of the
  project's top folder and of the package counts, and outside of them the paths that the source, a setting beside `Cargo.toml` or the
  source of the macro names, also when the file is not there yet, what the build script watches, and what it has made (`OUT_DIR`). Not counted: `node_modules`, the rest of cargo's output,
  `Cargo.lock`, and the Rust source of other packages of the project, unless the source or a setting names their folder. A macro that
  reads one of these is not noticed. From `.git` only HEAD, the branch it names, the index and the
  tags count, when the macro or the source holds the text `.git`. With more than 20000 files the crate is compiled whenever cargo asks.
* So for such a crate any of these files that changed means that it is compiled when cargo asks, and the crates above it too. A server that
  writes into the project's folder has the same effect.
* A crate that can reach a macro that starts programs, git for example, is never kept.
* Macros whose source was read count for less (`ASKS_FOR_CARGO_TOML` in `src/beside.rs`): only `Cargo.toml` for those of Bevy and some
  others, the files of the package for `doctest_file`.
* A database, the network, the clock, and files that only a variable names (`SQLX_OFFLINE_DIR`) are not compared. A macro that puts the
  time of a file into the program, as `rust-embed` does, gives after `cargo clean` the time from the first build as long as the content is
  the same.
* If such a macro holds the text `CARGO_MANIFEST_DIR`, it could make a number of the folder's name, which nobody finds in the result. Then
  the crate is shared with no other folder. Macros that use the folder only to open a file there are on a list by name and version, after
  reading their source (`src/beside.rs`), among them those of Bevy. A macro that asks for the working directory instead is not noticed.
  So in a second folder a crate is compiled again when it can reach, directly or through another crate, a macro that asks for the folder:
  those of Tauri, `rust-embed`, `sqlx`, `askama` and `diesel_migrations` do, and so may a macro crate of your own. They make code
  out of files in the folder, and compiling once more is better than a program made from the files of another folder.
* While rustc runs, somebody can write to a file, or move another one into its place with an old time. The time of the last change, which
  Windows keeps beside the time a program can set, tells of both, and then nothing is kept. Not noticed: a whole folder that is exchanged
  for another one in that moment. Where a drive has no such time (FAT, some network drives) only the time of the file counts.
* A macro that is not on the list does not read the variables that a terminal, an editor or a coding agent sets for its window, nor the names of
  a build server's temporary files. They are listed with their whole names (`script.rs`, `OF_THE_WINDOW`). A variable that only begins like
  one of them counts, and so does the number of a run. For a build script, which may read any, its program is searched for the names on the
  list as well. One that it puts together from parts is not found there, and neither is one that only a program it starts asks for.
* Files that keep size and modification time are unchanged. Cargo relies on this too.
* A macro from another crate does not make an exported macro here. One of this crate that does is noticed.
* The lists of known macros, derives and attributes are right about the crates they were made for. Whether a crate is one of them is looked up
  (`src/world.rs`): it has the name, and it was published or comes from a git repository. A crate of the project with such a name is another one. For `use other::*`
  the sources of that crate, and of those it hands on, are searched for macros. Not seen are the ones that another macro defines, and a crate that is handed on under
  a name given in `Cargo.toml`.
* A `const` function of another crate that returns the place of its caller (`#[track_caller]`) is not used in a constant here, unless the
  word `caller` stands in this crate too. The standard library has none but `Location::caller` itself.
