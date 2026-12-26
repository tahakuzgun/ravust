# The labels of this repository. Run it once, and again after a change here: pwsh .github/scripts/labels.ps1
# It adds and updates, and deletes nothing. It needs the GitHub command line, signed in.
$labels = @(
    # What it is. The first four come from the issue forms.
    @('wrong-program', 'b60205', 'The program differs from what rustc would have made. Before everything else'),
    @('build-fails', 'd93f0b', 'cargo alone builds it, with Ravust there is an error'),
    @('slower', 'fbca04', 'Takes longer than with cargo alone'),
    @('idea', 'a2eeef', 'Something Ravust could do, or do better'),
    @('documentation', '0075ca', 'Only texts'),
    @('performance', '1d76db', 'Shorter builds or less disk space'),
    @('tests', 'bfd4f2', 'The tests and what runs on GitHub'),
    @('release', '0e8a16', 'How a version is made and published'),
    @('raven-engine', '5319e7', 'Came up while working on Raven, my engine'),
    # Which part of Ravust it is about.
    @('A-linking', 'c2e0c6', 'Linking, and dependencies linked once'),
    @('A-store', 'c2e0c6', 'The store that all folders share'),
    @('A-crates-above', 'c2e0c6', 'Which crates stay after an edit'),
    @('A-macros', 'c2e0c6', 'Procedural macros and build scripts'),
    @('A-check', 'c2e0c6', 'cargo check and clippy'),
    @('A-commands', 'c2e0c6', 'setup, why, status and the other commands'),
    @('A-platforms', 'c2e0c6', 'Linux, macOS and other targets'),
    # Made by machines.
    @('nightly', '5319e7', 'Opened by the nightly run when something is red'),
    @('dependencies', 'c5def5', 'New versions of crates or actions, from Dependabot'),
    # What it needs next.
    @('needs-project', 'ededed', 'I can''t see it here yet: a project or steps are missing'),
    @('confirmed', '0e8a16', 'I have seen it on my own computer'),
    @('good first issue', '7057ff', 'Small, and the issue says where to begin'),
    @('help wanted', '008672', 'I would be glad if somebody took this')
)
foreach ($l in $labels) {
    gh label create $l[0] --color $l[1] --description $l[2] --force --repo tahakuzgun/ravust
    if ($LASTEXITCODE) { exit 1 }
}
