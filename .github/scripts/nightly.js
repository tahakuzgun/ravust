// What a nightly run says about itself: an issue that names what failed, or a comment where one for the same thing is open.
// Names of tests come out of logs. They are text here: only letters, digits, `_` and `:`, and never part of a command.
const LABEL = 'nightly'
const MOST = 50
const test = (name) => (/^[\w:]{1,200}$/.test(name) ? name.slice(0, 80) : null)
// The groups that are no suites, by the names that ci.py gives them.
const GROUPS = [
  [/^ripgrep prints/, 'ripgrep comparison'],
  [/random edits, machine code$/, 'random edits in a real project'],
  [/^random workspaces/, 'random workspaces and edits'],
  [/^the tests do not compile$/, 'compiling the tests'],
]
const JOBS = { suites: 'suites job', linux: 'Linux job', programs: 'programs job', advisories: 'check for known faults in dependencies' }

/** What failed, each once: tests by name, and what has none by its suite, group or job. */
function failed(rows, needs) {
  const all = []
  for (const r of rows.filter((r) => !r.ok)) {
    const group = GROUPS.find(([is]) => is.test(r.name))
    const names = group ? [] : (r.failed || []).map(test).filter(Boolean)
    all.push(...(names.length ? names : [group ? group[1] : `suite ${test(String(r.name)) || 'without a name'}`]))
  }
  // A job can end before it has written any result.
  const said = new Set(rows.filter((r) => !r.ok).map((r) => (GROUPS.slice(0, 3).some(([is]) => is.test(r.name)) ? 'programs' : 'suites')))
  for (const [job, { result }] of Object.entries(needs)) if (result !== 'success' && !said.has(job)) all.push(JOBS[job] || 'another job')
  return [...new Set(all)]
}

const title = (names) => (names.length === 1 ? `Nightly: ${names[0]} fails` : `Nightly: ${names[0]} and ${names.length - 1} more fail`)
/** Written into the text of an issue, so that a later night finds the one for the same test. */
const mark = (names) => `<!-- nightly: ${names.slice(0, MOST).join(', ')} -->`
const marked = (body) => ((body || '').match(/<!-- nightly: ([\w:, ]+) -->/) || ['', ''])[1].split(', ').filter(Boolean)

function text(rows, needs, commit, url) {
  const cell = (t, most) => String(t).replace(/[^\w:.,;()+=' -]/g, ' ').slice(0, most)
  const wrong = rows.filter((r) => !r.ok).flatMap((r) => (r.failed && r.failed.length ? r.failed : ['']).map((f) => `| ${cell(f, 200)} | ${cell(r.name, 100)} | ${cell(r.rust, 20)} |`))
  const red = Object.entries(needs).filter(([, j]) => j.result !== 'success').map(([n, j]) => `${n}: ${j.result}`)
  return [`The nightly run on ${commit} is red: ${red.join(', ')}. ${url}`, '',
    ...(wrong.length ? ['| Failed | Suite | Rust |', '|---|---|---|', ...wrong.slice(0, MOST), ...(wrong.length > MOST ? ['', `${wrong.length - MOST} more are in the log.`] : [])]
      : ['No single test is named as red, so the log has to say what happened.'])].join('\n')
}

module.exports = async ({ github, context, core, needs, rows }) => {
  const { owner, repo } = context.repo
  const [commit, url] = [context.sha.slice(0, 7), `${context.serverUrl}/${owner}/${repo}/actions/runs/${context.runId}`]
  // A run that somebody starts on a branch says it in its own summary and nowhere else.
  const isPublic = context.ref === 'refs/heads/main'
  const names = failed(rows, needs)
  const open = (await github.paginate(github.rest.issues.listForRepo, { owner, repo, state: 'open', labels: LABEL }))
    .filter((i) => !i.pull_request && i.user.login === 'github-actions[bot]')
  const todo = []
  if (names.length === 0) {
    for (const i of open) todo.push({ issue_number: i.number, body: `Green on ${commit}: ${url}` })
  } else {
    const body = text(rows, needs, commit, url)
    const left = new Set(names)
    for (const i of open) {
      const same = marked(i.body).filter((n) => names.includes(n))
      if (same.length === 0) continue
      todo.push({ issue_number: i.number, body })
      same.forEach((n) => left.delete(n))
    }
    if (left.size) todo.push({ title: title([...left]), labels: [LABEL], body: `${body}\n\n${mark([...left])}` })
  }
  for (const t of todo) {
    if (!isPublic) await core.summary.addRaw(`Not on main, so this is only shown here.\n\n**${t.title || `A comment in #${t.issue_number}`}**\n\n${t.body}\n\n`, true).write()
    else if (t.title) await github.rest.issues.create({ owner, repo, ...t })
    else await github.rest.issues.createComment({ owner, repo, ...t })
  }
  if (names.length) core.setFailed(title(names))
}
