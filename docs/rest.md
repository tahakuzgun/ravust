# When a trick rests

**The rule.** The tool is never noticeably slower than cargo. A trick that does not pay for a crate is left out there, and leaving it out
means that rustc and `link.exe` run as they do without the tool. What of this page is built stands at the end.

A call that is only handed on costs little. A tiny crate, 14 rounds, on a busy PC, so rough (medians, above rustc alone, after an edit):

| | library |
|---|---|
| sccache, which hands on every call with `-C incremental` | 18 ms |
| this tool, switched off | 13 ms |
| sccache with `SCCACHE_ALLOW_INCREMENTAL=cache` | 51 ms |
| this tool with all its work | 35 ms (a program: 86 ms) |

## The tricks, what they cost and what they give

| Trick | It costs, in every build | It gives | When it can give nothing |
|---|---|---|---|
| Comparing the interface | the message about the metadata is held back, comparing, notes | rustc for every crate above that stays | no crate of the project stands above |
| Notes about the last state | objects kept, notes written | rustc, when only something below changed or nothing at all | for "something below": no crate of the project below |
| Earlier states | the last state is put away | rustc, when an edit or a branch is taken back | nobody goes back |
| Linking in place | objects into slots, the program copied | the difference between the two links | small programs |

## The rule in numbers

1. For every crate the last three measured gains and costs of each trick are kept. A trick that cost more than it gave in all three rests.
2. Where the last column says that it can give nothing, it rests from the first edit on. Nobody has to pay three times to learn that.
3. A trick that rests is not tried blindly. For notes and earlier states the tool keeps a hash of the sources of the last five builds: when
   the source of now is one of them, a chance was missed, and the trick wakes up.
4. Linking in place cannot be judged without trying. It is tried again after 30 builds, or when the ordinary link takes twice as long.
5. It wakes up when the shape changes: a crate of the project above or below appears.
6. `ravust why` says it in one word for the crate: `resting`.

## A program with nothing of the project below (`miniserve`)

The first build stays as it is, so the second folder gets the program from the store. At the first edit that state is put away once: who
goes back to what was committed still gets it. After that only linking in place is left, if it pays. No notes, no kept objects.

## A program that is linked in no time

ripgrep is linked in half a second. Everything this tool can do about such a link takes as long as it saves. So when somebody edits a program whose last links
took less than 0.7 s, rustc is called with the very arguments of cargo: the linker is not this tool, nothing is written down for later, and nothing is patched.

* The same holds, however long the link takes, for a program that another linker than Microsoft's makes and this tool cannot make in two parts: `rust-lld` cannot patch, and the last link through this
  tool has noted that two parts were refused (`Links::parts`). After twenty such links it asks again. While a library below has lost code the call still goes through the tool, but straight on to the linker. Every linker that this tool does not know belongs here, too. With `rust-lld` and a program that can be made in two parts the tool stays.
  What is lost is a test program that would have stayed the same. It is linked again, beside the program that was edited.
* The time is measured at the links before that go through the tool, never guessed. When rustc takes more than twice as long as before and a second more, the next
  link goes through the tool again and is measured.
* The state before the first edit is put away as always, so an edit that is taken back brings the program back.
* The notes of a program with a longer link rest at an edit, too, but its links still go through the tool: one that is patched or made in two parts saves more than it costs.
* When a crate of the project below changes, the notes wake up: the program is compiled once as with cargo, and after the next such change only linked.
* `RAVUST_HANDS_OFF=0` switches this off, and so does whoever asks for all links in place (`RAVUST_INPLACE=now`) or in two parts (`RAVUST_ONCE=1`).

## When somebody will come back

An edit is seldom taken back to a text in the middle, a branch often. Git's own log (`logs/HEAD`) says which of the two it was: a checkout, a reset or a merge that moves
to another commit is a change of branch, a commit is none. After a change of branch the notes are written, for the way back, and at the next edits they rest.
Without git the old rules hold: the notes of a program with crates of the project below it are always written, and those of a program that stands alone rest from
the first edit on, but not for ten edits after somebody came back.

## Nothing is made for the next link while cargo waits

To patch a program, `link.exe` needs the program of last time and its own notes about it (`.ilk`). Making both takes longer than an ordinary
link: 4.6 seconds of processor time for miniserve against 2.9 (i5-12400F, one trace), and only the edits after that one are faster. Paid at
the first edit, that made the first edit slower than with cargo, and so the tests after a line, where two programs are linked.

So an edit without such notes is linked as cargo does it. Beside that link the objects are laid down, and the process that works when no build
runs (`ravust tidy-store`) lets the linker make its notes from them, with the lowest priority. The edits after that are patched. The same
holds after a crash of the linker and for a program that got a new function after one.

* When many objects come at once, also when a function of a library moved to another object for the first time, the list of objects gets longer, and the
  linker starts from nothing. In place that takes longer than an ordinary link, so such an edit is linked as cargo does it, too, and the quiet work follows.
* The quiet work holds a lock. A build that comes meanwhile does not wait for it, it links as cargo does.
* `link.exe` holds files of the target folder open, and lets nobody delete them by the name it got (`rust-lld` does, and Windows allows it for another name of the same file). cargo deletes
  the old library of a crate before it calls the compiler, and that ended a build with "failed to remove file". So while the linker works a guard (an opportunistic lock of Windows)
  lies on the files that cargo opens first, for its locks: a cargo that comes waits there, the work is told at once, ends the linker, and lets it go on. On a file system without such
  locks the linker is ended when cargo's lock is seen, which is looked for every 20 ms.
* It is also ended when a `cargo clean -p` starts anywhere. For a clean watching alone is too slow for a clean: on a full computer it had deleted its first file before the quiet work
  was given any time. So the quiet work also holds such a guard on `.ravust/!first`. Who deletes the target folder
  as cargo and the shells do, in the order of the names, comes to this file before any that is open, and Windows lets it wait until the linker is
  gone. The same guard lies there while files are compressed and while the image of the packages is made.
* What is left: `cargo clean -p <crate>` and a program that deletes in another order do not come to that file first, and a file system without
  such locks has none. In these seconds they can see "file in use"; the second try works. Builds of other projects change nothing.
* It is tried again up to five times. If it does not come to an end, `RAVUST_COLD_LOG` says so.
* It notes size and time of every library. If one is another one by then, what it made is thrown away.
* The mark `busy` lies there while it works. If it is stopped, the next link uses nothing of it.
* The ordinary link must have worked. An error of the person's own does not end linking in place.
* On battery, or with less free memory than 2 GB and four times the size of what the linker reads, nothing is made. The four is an estimate.
* Started by hand it works at once and leaves out what is being built just then.
* With `RAVUST_COLD_PACK=0` this process never starts by itself, and then nothing is patched.

## The first build, and a new branch

What the next folder needs is written after the build already. The notes of the project's own crates could follow the same way. They are only
good while no source was saved since rustc read it: who edits within the first seconds gets none for that crate, and the crates above are
compiled as with cargo. A second step, after the numbers of the first.

## Why this cannot make a wrong program

* The file with the times decides only whether something is left out. If it is missing, damaged or wrong, a build is slower, not different.
* Every way of leaving out exists today: no state is known (as after the first build), `RAVUST_NO_INPLACE`, `RAVUST_OFF`.
* Before a trick rests, what it wrote about the crate is taken away, so no old note can speak of a newer file. Waking up starts from nothing.
* **One thing may never rest.** If a library below was kept although generic code went away from it, the link needs that code from the tool
  (`linker::ghosts`). So before rustc is left alone with a program, every library of the project is asked for such code (`linker::has_ghosts`).
* Linking in place asks the program of the build before whether it has a section that must not have gaps. Without notes that program can be
  an older one. So the sections of the new program are looked at before it is handed over, too.

## What is built

* The rule for links in place (3 lost links, tried again after 30), and the preparation in the quiet.
* The rest of notes for an edited program.

Not built: the rest of comparing and of notes for all other crates, and notes that are written after the build.
