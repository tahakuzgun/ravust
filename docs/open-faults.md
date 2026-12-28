# Open faults

What is known to be wrong and not repaired. An entry goes when its test is green. Each one says which change it came with, the steps, what
cargo does and what the tool does, and the red test.

No wrong program and no failing build is known, apart from what the first two limits below allow. What was repaired has its test in `tests/`, and the commit says what it was.

## Known limits

* A macro, derive or attribute with a well-known name (`event!`, `Builder`, `instrument`) counts as the well-known one in two cases: it comes through a
  star import from a crate that hands on a third one with a star, under a name given in its `Cargo.toml` (`package = "..."`), or its definition was written by
  another macro. By its path, by a `use`, and by a star import in general it is seen.
* An object inside a library that rustc made, or in a package of the registry, names another library by its place in `.drectve`: a change of that library
  is not seen when nothing else changed. In the program's own objects, and in libraries of C beside the project, it is.
* Not a fault of the tool: a constant that asks for the place of its call through a `#[track_caller]` function, when the call stands in the text of a
  `macro_rules!` macro. After a new line above, cargo alone keeps the old number, because rustc takes it from its incremental state.
* Packages linked once: which of two C libraries with the same function a program gets hangs on the linker, so such programs keep the ordinary link (the log of
  `RAVUST_COLD_LOG` names the function). A C object with a start that the image holds for another program does the same until this program asks for all of it.

## Only lost time

* A second folder with Bevy's own source compiles 50 of its crates again, those above its macros. They ask `bevy_macro_utils` for the folder of the project, and as that crate lies in the
  project, too, nobody has read what it says today. Programs that take Bevy from the registry take them from the store.
* With `CARGO_TARGET_DIR` in mixed slashes (`C:/a\b`) the project's own crates are compiled again in a second folder.
* A crate that reads a file which its build script has written (`include!(concat!(env!("OUT_DIR"), ..))`) is compiled once more in the second folder when the first build left its work
  for later: the script's folder had no twin in the store yet, so `OUT_DIR` had another value ("variable OUT_DIR is different"). In nushell one crate, 4 s. Seen only when the work after
  a build runs by itself, as it does for everybody, and not with `RAVUST_COLD_PACK=0`.
