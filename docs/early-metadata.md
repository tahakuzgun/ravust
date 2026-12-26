# Passing the metadata on earlier

Cargo starts the dependents of a crate as soon as rustc says that the metadata exists. The machine code follows later. When an edited
crate of the project is compiled, the tool holds that message back until rustc has ended and the comparison is done, because the metadata
of before may be put in the place of the new one. In a change between two commits of nushell all 23 crates above `nu-protocol` waited for
its machine code: with cargo they start after 5 of its 42 seconds (one count on a busy 9600X).

## What goes out early

At the moment of the message (`Job::shows_more`) the tool looks for something public that is new: a function, type, constant, trait, module, method, field or
variant with a plain `pub`, which stands in a changed file, whose name rustc has just written into the metadata, and whose name the kept metadata
does not have as a word at all. Nothing under a `cfg` counts, because rustc notes the names of what it left out, too. When the comparison of the source also says that the interface changed, the message goes out at once. The compiler's own
record would say the same at the end: such an item is no private one, so every dependent is compiled. In every other case the message is held back as before.

A changed signature, or something that went away, is still held back. It could be told apart in the same way, but nothing has asked for it yet.

## Why it is right

1. **The dependents see what they would see without the tool.** They get the new metadata, and it is never taken back. This is what
   happens today for a crate that is compiled for another reason than an edit: its message was never held back.
2. **The decision is made once.** After the message went out, the end of the call must not compare again. Somebody can undo the edit
   while the compiler runs. A second look at the source would then find the old interface and put the old metadata back, under dependents
   that are being compiled against the new one. That would be a wrong program. So the call has to remember that the message is out, and
   from then on only the ordinary way is open: remember the new state, or nothing.
3. **The source that was compared can be another one than rustc read**, when it is saved in that moment. In this direction it does no
   harm: a wrong "the interface changed" only costs time. The state is not written down when a file was saved after the start, as today.
4. **rustc fails after the message.** The new metadata lies there without a library. Cargo stops, the dependents that ran are thrown away
   or stay with the hash of that metadata as the identity of their dependency. The state of the edited crate is still the one of before,
   and its metadata has another size and time than the one that lies there, so it is not taken for finished. The same happens today for a
   crate whose message is not held back; it needs a test here all the same.
5. **The crate turns out to be the same.** Then nothing public is new, and nothing was passed on.
6. **The build is stopped in between.** The mark `open` lies in the folder of the crate until its call ends, so nothing of it is used.
7. **A dependent asks for the identity while the crate is not finished.** `identity` finds no line in `ids` for the new file and takes
   the hash of the metadata. It is the same one that `remember` writes later: both hash the
   same file, and nobody writes into the metadata after the message.

8. **Who else looks at a crate that is not finished.** The comparison of a dependent asks about types in the crates below it (`is_type`),
   and reads their notes. Today that is done only for a crate whose dependencies all kept their identity, so none of them is being compiled.
   Point 7 holds only as long as this stays so. Whoever later compares a crate although something below it changed breaks it.
9. **Everything is dropped while others compile.** When rustc says that crates do not fit together, `start_over` deletes the folders of all
   crates. With messages that go out earlier more of them are being compiled in that moment. This is not looked into yet.

## Tests

`tests/start_early.rs`: which edits go out early, and that nothing is left to do after them; the edit is taken back after the message, while the compiler still
runs; the build is stopped after the message, with a dependent finished and without; an error that only comes with the machine code.
