# The first edit in a new folder

rustc compiles only the changed parts of a crate when it has its notes from the last compile (`target/debug/incremental`). In a new folder the crates of the project come
from the store, so there are no notes, and the first edit of a crate compiles all of it.

After a build the quiet work makes these notes for crates that somebody has edited in the last 30 days in another folder of the same project, the last edited first, eight at
most (`src/ahead.rs`). It repeats the call that cargo made and stops the compiler as soon as its notes are finished, before it writes the library.

A program that came from the store gets its notes too, also when nobody has edited it: at most two such programs in a folder, after the crates that were edited. rustc has them
complete before it links. So it is given a linker that does not exist, and the program in cargo's folder is never touched, it may even run. Test programs and build scripts get none.

## Why the notes are right

They come from the same compiler, call, folder and source as those of cargo's own build. rustc checks them itself at the next compile and throws away what does not fit.

## Why nothing else changes

* rustc wants the same `--out-dir`, or it uses no machine code again. So it writes metadata and list into cargo's folder. All files there are kept under a second name before and
  put back afterwards, with their time; new ones are deleted.
* No cargo gets into the folder during that time, with this tool or without it. The files that cargo opens first, for its locks, have a guard (an opportunistic lock of
  Windows): whoever opens or deletes one of them waits until the guard is gone, and the work is told at once.
* When a cargo comes into this folder, or `uninstall` or a new version asks the work to end, or less than 1.5 GB of memory are free, the compiler is ended, the files are put back
  and the guards go. The half notes are deleted. A build in another folder is no reason to stop, as the compiler runs at the lowest priority.
* After that it is tried again by itself, 10 seconds later, then 20, 40 and at most 120, for the quarter of an hour that the quiet work goes on, and after the next build. When eight
  tries or 150 processor seconds have come to nothing, this folder gets no notes any more. rustc writes what it knows only at its end, so half a compile cannot be kept.
* The compiler is tied to the process that holds the lock. If that one is killed, or the computer goes off, the files that were kept stay, with a note of where they belong
  (`.ravust/ahead-open`). The next call of the tool in this folder puts them back before anything else, unless the library has been built again since then.

## What it costs

One compile at the lowest priority for each such crate, and the space of its notes, both of which cargo alone spends for every crate of the project. In nushell, for the crate that
its history touches most often (33 crates above it): 27 to 35 processor seconds, 12 to 19 seconds on the clock while others built, and 444 MB in each new folder. It then saves
30 processor seconds at the first edit (25 to 28 instead of 55 to 65). Who never edits there has paid for nothing. Work that is cut short costs 150 processor seconds at most in one
folder, and then it ends for good. Nothing on battery, and nothing with less than 6 GB of free memory or 10 GB of free space; it is asked for again after two minutes.

## What it does not do

Who edits before the notes are ready waits as before. A library that nobody has edited in another folder gets none.

## Instead of taking the notes from the other folder

That works by hand (the trial used `--remap-path-prefix` with an invented name of the folder), and it needs no second compile.
But every compile of every folder would need the invented name, which then stands in the debug information of each object and would have to be written back after each edit.
