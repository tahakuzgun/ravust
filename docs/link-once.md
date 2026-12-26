# Can the link step nearly disappear?

An edit in a game made with Bevy takes 12 seconds, and nearly all of it is the link. No cache touches that. This page compares the ways to get
rid of it for a development build: any project, stable Rust, Windows, no change in the person's code. The tool does D, see the end.

## D: link the packages once, at a fixed address (the way to go: Bevy agrees)

The linker spends its time on code that never changes: the packages and the standard library. So link that part once, into an image of its own
(`packages.dll`) that always lies at the same address. After an edit only the project's own object files are linked, and every reference into the
packages is a number that is already known. The object files are those of the ordinary build. rustc is not told anything.

Tried by hand (`bench/research/thin_link.py`), Rust 1.101.0, debug build with full debug information, Ryzen 5 9600X while others used it, processor
seconds:

| Program | Whole link, `link.exe` | Packages, once | Own part, each edit |
|---|---|---|---|
| ripgrep, 48 libraries | 1.2 to 1.5 | 0.8 to 1.1 | 0.30 to 0.64 |
| a small game made with Bevy, 327 libraries, i5-12400F | 21.9 | 26.9 | 0.1 to 0.25 |

On the clock: ripgrep 0.3 to 0.6 s for the own part. The game: **0.35 s in place of 8.9 s**, and 14.9 s once for the packages. `link.exe` needs up to 11.3 GB
of memory for the whole game, `rust-lld` 0.05 GB for the own part. A whole edit is 11.6 s with cargo; with 1.4 s of compiler it would be about 2.7 s. That is
reckoned, not measured, and needs the 1.65 million addresses in an index: the script reads them as text, 3.6 s each time. The first own part after the
image was made took 8.6 s of waiting with 0.25 processor seconds, probably for the disk. `packages.dll` 221 MB, its `.pdb` 2.1 GB, `program.exe` 0.2 MB, its `.pdb` 3 MB.

The game ran for 300 frames in a hidden window through both images, with the output and the exit code of the ordinary one.

What was the same as in the ordinary program:
* ripgrep: version, a search with all threads, the text and code of an error.
* Two small programs: caught panics with their values, threads, thread locals of the program and of a package, a changing static of a package, addresses
  of functions, trait objects, a logger, error types, exit codes, and backtraces with every file and line through both images.

Why it can be right: every object file is in exactly one of the two images, so nothing exists twice (no second static, no second type id). A name the
packages' image does not hold is taken from its library into the program. That was tried too.

| Part of the program | In two images |
|---|---|
| Code and constants | the object files of the ordinary build, each in one image only |
| Statics | once, in the image that holds their object file; tried from both sides |
| Thread locals | each image has its own table; rustc reaches the thread locals of another crate through a function, never directly; tried with a constant and a lazy one, two threads |
| Start functions (`.CRT$XCU`) | run once and in cargo's order, by one list in the program (below). A project with a start function of an earlier group than `XCU` keeps the ordinary link |
| COMDATs (one kept of many) | Rust writes them only for constants and the type of a panic. C++ writes more: a name found in both images keeps the ordinary link |
| Debug information | two `.pdb` files, one for each image. Asked through `dbghelp`: a line of a package is found in `packages.dll`, a line of the project in the program, with the same function names as in the ordinary program. An inlined function has lines in both. Visual Studio and WinDbg not tried |

What it needs:
* `rust-lld` for the own part. Every stable toolchain for Windows brings it. **Microsoft's linker takes the same input, reports success and writes a
  program that crashes**: it adds the image's address once too often. The smallest input for that is `bench/research/link_absolute.py`.
* The packages' image below 4 GB, because an object file keeps a fixed address in 32 bits.

What is different and has to be told:
* The program needs `packages.dll`, beside it or in the store ("How a program finds its packages" below). Release builds stay as they are.
* Its address in memory is always the same (no random placement). If something else lies there, Windows does not start the program.
* Two `.pdb` files instead of one.

When the ordinary link has to stay, each tried with a small program:

| Case | Two images without a check | How it is recognised |
|---|---|---|
| A table that is collected in a section of its own (`linkme`) | **wrong without a word: one entry is missing** | an own object has a section that is not in every program |
| The same through `inventory` (`.CRT$XCU`) | right | |
| An allocator of the project | the packages' image cannot be linked | the linker reports it |
| A package calls a function of the project | the packages' image cannot be linked | the linker reports it |
| C++ in a package and in the project, with an inline static of a common header | **wrong without a word: 1 where 3 is right, because there are two of it** | after the link: a variable whose name is in both images. In three programs without C++ of their own: none. It also hits constants that every C++ object has, so a project with C++ of its own mostly keeps the ordinary link |
| Exceptions, memory and texts handed over between the C++ of both | right | |

Still to be written: an own object that reaches into a thread local of a package directly, and a manifest (`rust-lld` wants `mt.exe`).

One image can serve many programs: with everything the packages hold it is 0.07 % larger in ripgrep, and two small programs with different needs ran
on the same image. A package that the image does not hold is linked into the program. What its objects need has to be looked up in the image as well:
the first version of the script did not, and half of the standard library came in a second time, with a second panic counter. The output was still
right, only the comparison of the variables showed it. So that comparison belongs into every such link.

Not known yet: a stop in a debugger, a virus scanner that sees a new `.exe` more often, Windows with forced random
placement, how much of a second checkout and of many test programs it saves. The last could be large, on the disk too, because 20 test programs
would share one copy of the packages. That is a thought, not a measurement.

Effort: the trial is 90 lines. In the tool: choosing the objects, the refusals above, the places of the DLL (`deps`, `debug`, tests), the store, a crash in
between, tests. About the size of linking in place.

## A: the packages as a Rust DLL (`dynamic_linking` of Bevy, `cargo-add-dynamic`)

* A Windows DLL can export 65,535 names, and Bevy has met that limit ([bevy#1110](https://github.com/bevyengine/bevy/issues/1110), open since 2020). Bevy's own
  settings say that shared generics have to be off for it on Windows. That switch is nightly only, and a development build on stable has it on
  (`Options::share_generics` in `rustc_session`).
* rustc has to be told, so other object files come out, and cargo has to see another crate.
* D has the same gain without both. For Bevy: not measured yet.

## B: the same link, faster

* The `.pdb` is most of it: ripgrep 1.2 to 1.5 processor seconds with it, 0.31 to 0.33 without. For Bevy: not measured yet.
* Leaving the debug information in the object files is not there on Windows: `split-debuginfo=unpacked` is "not supported on Windows MSVC".
* Less of it (`line-tables-only`) is a setting of the person and changes what a debugger shows. We can recommend it, not do it.
* `rust-lld` for the whole link: 0.98 to 1.17, with a shorter wait. We dropped it before because it cannot patch.

## C: patch the running program (Subsecond of Dioxus)

* Needs calls to `subsecond::call` in the program or its framework, and a running program. Changed structs are not supported, and only the crate with
  `main.rs` is patched. So it is not for any project.
* Its "ThinLink" is what led to D: it links a small piece against the addresses of the running program.

## Order

1. Bevy by hand: does it run, and how long does the own part take. If it does not work there, this page ends here.
2. One small program per refusal, before any code.
3. Then the tool, behind a switch, for debug builds only.

## Where this stands (25 December)

The tool does it by itself (`src/once.rs`, `src/coff.rs`, on for development builds, `RAVUST_ONCE=0` turns it off). The first link is the ordinary one. In the quiet it makes an image without debug information and then one with the names and lines of all functions (`RAVUST_ONCE=full`: with everything). An edit uses the best one that is there. In small programs this works for the program, a crate below it, examples with fewer packages and exported names, with the same output and backtraces as without the tool. Six small programs that must keep the ordinary link do.

### How a program finds its packages

Windows would load `packages-*.dll` itself when the program's import table names it. Tried on Windows 11 with a small program (26300): a plain name is found only beside the program, so a copy does not
start; a full path is found from everywhere, with letters outside ASCII only when the computer's old code page has them, but there is no second try, so with an empty store every program would stop
working while cargo calls it fresh. So the program has no such entry. It begins with 150 bytes of its own (`coff::start`): they ask Windows for the file beside the program, then for the one in the
store, and go on to where the program begins otherwise. The references into the packages are fixed addresses, so nothing else has to be filled in. If neither is there, it says which
file is missing and where it looked, on the error output or in a window, and ends with `0xC0000135`.

An image that lies in a target folder which is still there is never deleted. After 14 days without one (or when four newer ones are there) all of it goes but the `.dll`, for programs that were copied, and
after 60 more days that one too. An image in a target folder that no program there has any more is deleted there.

### When a file of the image is damaged

A power cut can leave a file with its whole length and zeros in the place of its content, and a drive or another program can change one at any time. So the file that says that
an image is finished (`good`) is a seal (`src/seal.rs`): the length, the time and a hash of the image, of its addresses and of every list that belongs to it, and a hash of these lines.
All of them are flushed to the drive before the seal is written. A link compares

* the seal with its own hash, and length and time of every file, at each link;
* the hash of every list it reads, at each link: they are in the memory anyway;
* the hash of the image itself when it gets a place beside a program where it was not, and when Windows notes that the file was changed since this program was linked last. Nobody
  can set that time, but another folder that takes the same file changes it, too, and then it is read once more.

If something is not as it was, the seal is deleted, the program is linked as cargo does it, and the quiet work makes the image again. Not looked at are the content of the debug
information (`.pdb`; only its length and time are, and no program reads it to run), a drive that changes bits of the image without a word to Windows after it was laid beside a program, and
the copy in a target folder on another drive than the store.

### Which programs

Those whose ordinary link took 0.7 s or more the last time. A smaller one is quicker with the link in place: `native` took 0.7 s for an edit in two parts and 0.5 s without (i5-12400F). In a
new folder nobody knows the time yet; then an image that is there is used, and none is asked for before the first link has shown how long it takes.

### On an i5-12400F, alone, Bevy

Edits 2.37 to 2.57 s, with cargo 11.6 to 11.8 s. The quiet work for the images took 159 s once, 61 s of it processor.

## Packages above a crate of the project

Who repairs a package puts a folder into its place (`[patch]`), and then it is a crate of the project with packages above it. The packages cannot be linked alone then. The quiet work finds out which crates of
the project they ask for, and what those need in turn (`once::needed`), puts them into the image and notes their names. That is never wrong, because every object is in one of the parts and the image is named
by what is in it. When such a crate is edited, the next link is the ordinary one and a new image is made.

A program for which two parts are refused is not asked again for the same packages for twenty links (`Links::refused`).

## Refused because a wrong program came out

Each was found with a small program on 26 December and has a test:

- A C library that the linker is given by itself (`static:-bundle`, vcpkg, `pragma comment(lib)`) and that the project and a package both use: it would be in both parts, and what it counts would be there twice.
- A stack or heap of more than 64 MB: Windows lays it before the program begins, and there may be no place left for the packages.
- A callback for threads (`.CRT$XL..`) in the project: Windows calls it before the packages are there.

A file of resources belongs to the program that has it, so an image with one is not used for another program.

On another drive the image is copied beside the program. A copy that was stopped had the right size and the wrong content, and it stayed. It gets its name now when it is whole, and one with another time than the image in the store is made again.

## What runs at the start and at the end

`inventory`, `typetag` and Bevy's `Reflect` write functions into a list of the C runtime (`.CRT$XCU`) that runs before `main`. Each of two parts would run its own list, the packages' first. So the packages' image has an empty list:
after it is linked, the addresses are taken out of its list and written down with the library and the names of the object that brought each of them (`once::take_out`). The project's part gets one list with everything in it, and one
runtime runs it: that of the program, or, with `+crt-static`, the one in the image.

A list that is full after all makes every function run twice, and what `inventory` has collected becomes a circle: a program of 1041 such functions never came to its first line. The zeros had been written and were not in the file.
`rust-lld` writes its output through a view of the file, and until that is on the disk Windows drops zeros that are written into it, without an error (other bytes stay). So the file is flushed before the list is emptied. Nobody relies on that: the finished file is read again after the image is made, at every link and when a program comes back (`once::is_emptied`). One with a full list is made again, and the link is an ordinary one.

The order is the one Microsoft's linker makes. First come the project's objects as they stand in the call. Then it goes through the libraries as they stand in the call and takes out of each what is asked for at that moment, in the
order in which it was asked. The first who asks is `symbols.o`, a file that rustc writes for each program: it names whatever Rust has for the start. Measured with 50 programs of objects that ask for each other at random: the order
was this one in all of them. That is for programs that Microsoft's linker makes. The project's part is always linked by `rust-lld`, so the objects of the project's libraries that start something are given to it as files, in this order, between small objects
with the packages' addresses (`once::in_order`).

When the program itself is made by `rust-lld`, the same linker finds the order again. Nothing is taken out of a library. Each package that starts something is replaced, at its place in the call, by a small library whose objects give
the same names and have the addresses in their list (`once::stand_ins`). So the linker goes the same way as in one piece.

C++ has something for the start as soon as a variable begins with the value of a function, and `symbols.o` does not name it. Such an object is in a program only when somebody asks for something in it, and that the linker finds out:
the project's libraries are given to it whole, and none of these objects as a file. A package with one goes with the project (`once::with_the_project`), together with the packages that ask for it, up to 32 MB. With `rust-lld` its place is that of one piece. With Microsoft's linker it is
not known, so there the ordinary link stays when anything else starts, too.

C++ lets many objects give the same name, and the linker keeps one of them. When the project's part and the image both have such a name each keeps its own. That is allowed for three kinds
(`once::may_be_in_both`): what the compiler makes itself (types, exceptions, texts, numbers), functions of the namespace `std`, and five names of the C runtime's headers. Anything else that both have keeps the ordinary link:
a variable would have two values, and libraries of C++ use the address of a constant or a function to tell types apart.

### Is it in the program at all?

An object of a library is in a program when somebody who is in it asks for one of its names. Three things went wrong there, found on 26 December with 21,000 random projects that have C++ in packages and in their own crates:

- The image has what any object of the project's libraries asks for, also an object that the program itself never takes. So what C++ of a package has for the start ran, and in cargo's program it did not. Now somebody who is in the program for certain has to ask for something
  that leads there (`src/reach.rs`). The quiet work writes down which names lead to such an object (`leads`), and each link goes through the project's own objects from those of the call onwards. `symbols.o` names whatever Rust has, so for Rust nothing changes.
- An edit asks for an object of a package that the image lacks, and it goes into the project's part. It brought a variable of a header a second time. What comes that way is now compared with the image like the project's own names (`once::fetch`).
- Microsoft's linker, when it patches the program of the last time, keeps every object of a library that was ever in it, asked for or not. What such an object has for the start still ran. That has nothing to do with two parts. A link in place now writes down in a word by what those objects
  come into the program (`reach::word`), beside the linker, so that nobody waits. While the word stays the same they are in it as in a link from nothing. When it changes, or when a crate of the project itself has such an object, the program is linked as cargo does it. Without such an
  object in any library, and most projects have none, nothing changes.
  The libraries that rustc writes into a new folder at each link (`raw-dylib`) count by name and content, otherwise the word would never stay the same. Ten plain edits of nushell and ten of a Bevy game: none thrown away; nushell needs 0.5 to 0.7 s for it beside the linker.

When no program can be made with an image, whatever is in the project, the quiet work writes that down for these packages (`once::refuses`). Then nobody reads the project's objects for nothing, and `rust-lld`, which cannot patch
either, gets the very arguments of rustc.

At the end `atexit` calls what was registered, the last one first. The runtime of a library for Windows keeps a list of its own for that, which runs when Windows takes the library away, after everything else and after the output
was written. The image tells its runtime that it is a program (`coff::entry`), so there is one list for both parts. The values of the first thread (`thread_local!`) go after it. Rust's standard library asks Windows
whether it lies in a program or in a library, where they would go first, and hears that it is the program (`coff::whose`). An object of C++ with a value of a thread that does something at the end keeps the ordinary link, except with
`+crt-static`.

## Two parts or in place

The project's part is linked anew at every edit, and most of that is the debug information of the project's own code. For nushell (24 crates in its part) that takes 5.4 s on the i5, and to patch the program in
one piece 2.8 s. So when the own part took 2 s or more, what the linker needs to patch is made in the quiet, and the next edits are patched. As soon as both times are known the quicker way is taken
(`Links::prefers_place`). When there is nothing to patch, after a change of branch for example, the program is linked in two parts and prepared again.

## A program with the C runtime inside (`+crt-static`)

ripgrep, miniserve and nushell ask for that in their `.cargo/config.toml`. With a runtime in each part there would be two memories, two `errno`, two lists for the end. So there is one, and it lies in the
packages' image:

- The image is a library for Windows, but the runtime in it is the one of a program: `mainCRTStartup` is linked into it. The program's first 150 bytes load the image, write down where `main` is, and go on to
  that beginning. Behind the image's own door is nothing, so the runtime does not start a second time (`coff::door`).
- The project's part is linked without any library of a C runtime. It gets the addresses of the one in the image. What the image does not have is an error of the linker, and the ordinary link follows. The
  image has from the beginning what compilers ask for by themselves (memory, arithmetic, exceptions).
- The project's part has thread locals of its own, whose head normally comes with the runtime (`coff::thread_locals`).
- A package that asks with `GetModuleHandleExW` which file its code is in hears the program. Rust's standard library asks, and in a library it drops the values of the first thread before C's list for the end
  is through.

Tried, with the same output and exit code as cargo's program: memory taken in one part and given back in the other, `errno`, the locale, environment, `atexit` of both parts, signals, `assert`, `abort`, `exit`,
text of `puts` that waits at the end (and is lost with `std::process::exit`, as in one piece), panics across the border, backtraces, a second thread at work while the program ends, C++ in a package with
exceptions, objects made at the start and values of a thread, a program without a console. miniserve was compared with cargo's: files, ranges, compression, zip, login, TLS, texts and codes of errors.

What the project has for the start lies in its own part, where the runtime does not look. An object of ours in the image is the only one with an entry in that list, and its entry runs the program's list (`coff::first`). A panic, `abort`
or `exit` in it ends the program in the same way.

The ordinary link stays when the project has anything else in those lists (`.CRT$X..`: earlier, at the end, for a thread), has no `main` or begins elsewhere, or has C++ whose headers bring variables that a package has, too.

i5-12400F, one round each, cargo / before / after: miniserve in a second folder 36.3 / 7.4 / 5.7 s, the first edit 5.3 / 5.6 / 4.7 s, an edit 3.3 / 3.0 / 2.7 s. The 5.7 s come mostly from the kept objects, which are
unpacked side by side now. After the first build the quiet work takes 21 instead of 11 seconds of the processor and the store 621 instead of 302 MB. The new way pays only since the contents of the packages are
remembered from one link to the next (`slots::Contents`): before that an edit took 3.3 s.

## What a package learns from its own module handle

A package that asks for the image it lies in (`__ImageBase`) gets `packages-*.dll` and not the program. winit 0.30.13, which Bevy uses, is a real one. Read in its source, it hands the handle to four calls:

- `RegisterClassExW`, for its windows and for one invisible window. Windows keeps a class by name and module.
- `CreateWindowExW` for the same windows, with the same handle. So it finds the class it has registered. A class of the same name that the program registers itself belongs to another module and does not clash. In one image it would be the same class, and winit ignores the error of a second registration.
- `LoadImageW` in `Icon::from_resource`. This looks for an icon in the resources of that module. An icon that a build script brings as a library (`.lib`) goes into both parts, so it is found. A `.res` file on the command line, as nushell has one, goes into both parts as well.

The Bevy game ran in two parts with its window off the screen. The icon has been followed in the source only, there is no test for it yet. A package that asks for the program (`GetModuleHandleW(null)`) gets the program, as before.
