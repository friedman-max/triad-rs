'use strict'

// Decision logic for .github/workflows/pr-hygiene.yml.
// github-script loads this file with require() from the workspace.

const TRUNK = 'main'
const MARKERS = {
  stacked: '<!-- triad-pr-hygiene:stacked-base -->',
  conflicts: '<!-- triad-pr-hygiene:needs-rebase -->',
  order: '<!-- triad-pr-hygiene:merge-order -->',
}
const LABELS = {
  stacked: 'stacked',
  needsRebase: 'needs-rebase',
}
const LABEL_SPEC = {
  stacked: {
    color: 'FBCA04',
    description: 'Base branch is not main. Retarget to main after the parent merges.',
  },
  'needs-rebase': {
    color: 'D93F0B',
    description: 'GitHub reports this pull request as CONFLICTING.',
  },
}

const BOT_LOGIN = 'github-actions[bot]'

function updatesConflictLabels(eventName) {
  return eventName === 'push' || eventName === 'schedule' || eventName === 'workflow_dispatch'
}

// A push to main does not open a new pull_request run on a child, so the
// stacked comment and label have to be refreshed from here. workflow_run and
// a closed pull request refresh them too, so a closed parent is not left
// looking open.
function refreshesStackedBases(eventName, action) {
  if (
    eventName === 'push' ||
    eventName === 'schedule' ||
    eventName === 'workflow_dispatch' ||
    eventName === 'workflow_run'
  ) {
    return true
  }
  return eventName === 'pull_request' && action === 'closed'
}

function isBotComment(comment) {
  return Boolean(comment && comment.user && comment.user.login === BOT_LOGIN)
}

function httpStatus(error) {
  if (!error) return 0
  if (typeof error.status === 'number') return error.status
  if (error.response && typeof error.response.status === 'number') return error.response.status
  return 0
}

function delay(ms) {
  return new Promise((resolve) => {
    setTimeout(resolve, ms)
  })
}

async function listAll(route, params) {
  const items = []
  for (let page = 1; page <= 20; page++) {
    const { data } = await route({ ...params, per_page: 100, page })
    const batch = Array.isArray(data) ? data : []
    items.push(...batch)
    if (batch.length < 100) break
  }
  return items
}

async function pool(items, limit, fn) {
  const queue = items.slice()
  const workers = []
  const count = Math.min(limit, queue.length)
  for (let i = 0; i < count; i++) {
    workers.push(
      (async () => {
        for (;;) {
          const item = queue.shift()
          if (!item) return
          await fn(item)
        }
      })(),
    )
  }
  await Promise.all(workers)
}

function labelNames(pull) {
  return (pull.labels || []).map((label) => (typeof label === 'string' ? label : label.name))
}

function normalize(pull, extra) {
  const more = extra || {}
  return {
    number: pull.number,
    title: pull.title || '',
    url: pull.html_url || '',
    createdAt: pull.created_at || '',
    baseRef: pull.base && pull.base.ref,
    headRef: pull.head && pull.head.ref,
    sha: pull.head && pull.head.sha,
    draft: Boolean(pull.draft),
    author: pull.user ? pull.user.login : '',
    labels: labelNames(pull),
    state: pull.state,
    merged_at: pull.merged_at || null,
    conflict: more.conflict || 'UNKNOWN',
    mergeableState: more.mergeableState || 'unknown',
    ci: more.ci || 'none',
  }
}

function isInfra(pull) {
  const login = String(pull.author || '').toLowerCase()
  const head = String(pull.headRef || '').toLowerCase()
  const title = String(pull.title || '').trim().toLowerCase()
  const labels = (pull.labels || []).map((label) => String(label).toLowerCase())
  if (login === 'dependabot[bot]' || login === 'dependabot' || login.includes('renovate')) return true
  if (head.startsWith('dependabot/') || head.startsWith('renovate/')) return true
  if (labels.includes('dependencies') || labels.includes('github_actions')) return true
  if (/^(ci|build)(\([^)]*\))?!?:/.test(title)) return true
  if (/^chore\(deps\)/.test(title)) return true
  return false
}

function byPriority(a, b) {
  const tier = (isInfra(a) ? 0 : 1) - (isInfra(b) ? 0 : 1)
  if (tier !== 0) return tier
  if (a.createdAt !== b.createdAt) return a.createdAt < b.createdAt ? -1 : 1
  return a.number - b.number
}

// Parents before children. Among pulls that are ready to merge, dependency and
// CI pulls come before features, then older pulls. A cycle cannot happen with
// one base per pull; leftovers are still emitted so the list stays complete.
function suggestOrder(pulls) {
  const list = pulls.map((pull) => ({ ...pull }))
  const byHead = new Map()
  for (const pull of list) {
    const existing = byHead.get(pull.headRef)
    if (!existing || pull.number < existing.number) byHead.set(pull.headRef, pull)
  }
  const childrenOf = new Map()
  const parentOf = new Map()
  for (const pull of list) {
    const parent = byHead.get(pull.baseRef)
    if (!parent || parent.number === pull.number) continue
    parentOf.set(pull.number, parent.number)
    if (!childrenOf.has(parent.number)) childrenOf.set(parent.number, [])
    childrenOf.get(parent.number).push(pull.number)
  }
  const indegree = new Map(list.map((pull) => [pull.number, parentOf.has(pull.number) ? 1 : 0]))
  const byNumber = new Map(list.map((pull) => [pull.number, pull]))
  const ready = list.filter((pull) => indegree.get(pull.number) === 0)
  const ordered = []
  const seen = new Set()
  while (ready.length > 0) {
    ready.sort(byPriority)
    const next = ready.shift()
    if (seen.has(next.number)) continue
    seen.add(next.number)
    ordered.push(next)
    for (const childNumber of childrenOf.get(next.number) || []) {
      indegree.set(childNumber, indegree.get(childNumber) - 1)
      if (indegree.get(childNumber) === 0) ready.push(byNumber.get(childNumber))
    }
  }
  const rest = list.filter((pull) => !seen.has(pull.number)).sort(byPriority)
  for (const pull of rest) ordered.push(pull)
  return ordered.map((pull, index) => ({
    ...pull,
    order: index + 1,
    parent: parentOf.get(pull.number) || null,
    infra: isInfra(pull),
  }))
}

function decideBase({ baseRef, trunk, candidates }) {
  if (baseRef === trunk) {
    return { stacked: false, fail: false, parent: null, how: null }
  }
  const open = candidates.filter((pull) => pull.state === 'open')
  if (open.length > 0) {
    open.sort((a, b) => b.number - a.number)
    return { stacked: true, fail: false, parent: open[0], how: 'open' }
  }
  const closed = candidates.filter((pull) => pull.state === 'closed')
  if (closed.length > 0) {
    closed.sort((a, b) => b.number - a.number)
    const parent = closed[0]
    return { stacked: true, fail: true, parent, how: parent.merged_at ? 'merged' : 'closed' }
  }
  return { stacked: true, fail: false, parent: null, how: null }
}

// REST mergeable is null until GitHub finishes a background job.
// mergeable false, or mergeable_state dirty, is the CONFLICTING case.
function classifyMergeable(pull) {
  const state = (pull && pull.mergeable_state) || 'unknown'
  if (!pull || pull.mergeable == null || state === 'unknown') {
    return { conflict: 'UNKNOWN', mergeableState: state }
  }
  if (pull.mergeable === false || state === 'dirty') {
    return { conflict: 'CONFLICTING', mergeableState: state }
  }
  return { conflict: 'MERGEABLE', mergeableState: state }
}

function conflictCell(pull) {
  if (pull.conflict === 'CONFLICTING') return 'CONFLICTING'
  if (pull.conflict === 'UNKNOWN') return 'UNKNOWN'
  return pull.mergeableState
}

function ciRollup(checkRuns) {
  if (!checkRuns || checkRuns.length === 0) return 'none'
  const inFlight = new Set(['queued', 'in_progress', 'pending', 'waiting', 'requested'])
  if (checkRuns.some((run) => inFlight.has(run.status))) return 'pending'
  const bad = new Set(['failure', 'cancelled', 'timed_out', 'startup_failure', 'action_required', 'stale'])
  if (checkRuns.some((run) => bad.has(run.conclusion))) return 'failing'
  const good = new Set(['success', 'skipped', 'neutral'])
  if (checkRuns.every((run) => good.has(run.conclusion))) return 'passing'
  return 'pending'
}

function failMessage({ number, baseRef, decision }) {
  const how = decision.how === 'merged' ? 'already merged' : 'already closed'
  return (
    `Base branch '${baseRef}' is the head of pull request #${decision.parent.number}, which is ${how}. ` +
    `Retarget this pull request to main: gh pr edit ${number} --base ${TRUNK}`
  )
}

function renderStacked({ number, baseRef, decision, docUrl }) {
  const edit = `gh pr edit ${number} --base ${TRUNK}`
  if (decision.fail) {
    const how = decision.how === 'merged' ? 'already merged' : 'already closed'
    return [
      `**Retarget this pull request.** Base \`${baseRef}\` is the head of #${decision.parent.number}, which is ${how}.`,
      '',
      'Retarget this pull request to `main`:',
      '',
      '```sh',
      edit,
      '```',
      '',
      `A merge into that parent branch leaves the commits off \`main\`. Rebase onto \`main\` or cherry-pick them. See [docs/merging.md](${docUrl}).`,
    ].join('\n')
  }
  const parentLine = decision.parent
    ? `The parent pull request is #${decision.parent.number}, and it is still open. Merge that parent first.`
    : `No open pull request has \`${baseRef}\` as its head.`
  return [
    `**Stacked pull request.** Base is \`${baseRef}\`, a branch other than \`main\`.`,
    '',
    parentLine,
    '',
    'Right after the parent merges, retarget this pull request to `main`:',
    '',
    '```sh',
    edit,
    '```',
    '',
    `Merging into a parent branch that has already been squash-merged drops the commits. See [docs/merging.md](${docUrl}).`,
  ].join('\n')
}

function renderStackedClear(docUrl) {
  return [
    'Base is `main`. The stacked-base warning is cleared and the `stacked` label was removed.',
    '',
    `[docs/merging.md](${docUrl}).`,
  ].join('\n')
}

function renderConflict({ baseRef, mergeableState, docUrl, resolved }) {
  if (resolved) {
    return [
      `Conflicts are cleared. GitHub reports \`${mergeableState}\`.`,
      '',
      `The \`needs-rebase\` label was removed. [docs/merging.md](${docUrl}).`,
    ].join('\n')
  }
  return [
    `**This pull request conflicts with \`${baseRef}\`.** GitHub reports \`CONFLICTING\` (\`mergeable_state\`: \`${mergeableState}\`).`,
    '',
    'Rebase onto the base. When `Cargo.lock` conflicts, restore the base lockfile and run `cargo metadata --format-version 1` so only unsatisfied entries move. Then run `scripts/check.sh` and `cargo deny --locked check`.',
    '',
    `Checklist: [docs/merging.md](${docUrl}).`,
  ].join('\n')
}

function escapeCell(value) {
  return String(value || '')
    .replace(/\r?\n/g, ' ')
    .replace(/\|/g, '\\|')
    .replace(/\[/g, '\\[')
    .replace(/\]/g, '\\]')
}

function renderMergeOrder(ordered, docUrl) {
  const lines = [
    'Suggested merge order for the open pull requests.',
    '',
    'Parents come before children. Dependency and CI pull requests come before features. Otherwise older pull requests come first. After each merge, rebase the rest onto `main`.',
    '',
    `Rule: [docs/merging.md](${docUrl}).`,
    '',
  ]
  if (ordered.length === 0) {
    lines.push('No open pull requests.')
    return lines.join('\n')
  }
  lines.push('| Order | Pull request | Base | Conflicts | CI | Notes |')
  lines.push('| --- | --- | --- | --- | --- | --- |')
  for (const pull of ordered) {
    const title = escapeCell(pull.title).slice(0, 80)
    const notes = []
    if (pull.stackNote) notes.push(pull.stackNote)
    else if (pull.parent) notes.push(`child of #${pull.parent}`)
    notes.push(pull.infra ? 'dependency/CI' : 'feature')
    if (pull.draft) notes.push('draft')
    const link = `[#${pull.number} ${title}](${pull.url})`
    lines.push(
      `| ${pull.order} | ${link} | \`${pull.baseRef}\` | ${conflictCell(pull)} | ${pull.ci} | ${notes.join(', ')} |`,
    )
  }
  lines.push('')
  lines.push(
    '`CONFLICTING` comes from the pull request `mergeable` field. The `needs-rebase` label is updated on a push to `main`, on the daily schedule, and on a manual run.',
  )
  return lines.join('\n')
}

function commentPlan(comments, marker, body) {
  const full = `${marker}\n${body.trim()}\n`
  const matches = (comments || []).filter(
    (comment) => isBotComment(comment) && typeof comment.body === 'string' && comment.body.includes(marker),
  )
  if (matches.length === 0) {
    return { action: 'create', body: full, deleteIds: [] }
  }
  const [keep, ...dupes] = matches
  return {
    action: keep.body === full ? 'keep' : 'update',
    commentId: keep.id,
    body: full,
    deleteIds: dupes.map((comment) => comment.id),
  }
}

async function syncComment(github, { owner, repo, issueNumber, marker, body, create }) {
  const comments = await listAll(github.rest.issues.listComments, { owner, repo, issue_number: issueNumber })
  const plan = commentPlan(comments, marker, body)
  if (plan.action === 'create') {
    if (!create) return plan
    await github.rest.issues.createComment({ owner, repo, issue_number: issueNumber, body: plan.body })
  } else if (plan.action === 'update') {
    await github.rest.issues.updateComment({ owner, repo, comment_id: plan.commentId, body: plan.body })
  }
  for (const commentId of plan.deleteIds) {
    await github.rest.issues.deleteComment({ owner, repo, comment_id: commentId })
  }
  return plan
}

async function addLabel(github, owner, repo, issueNumber, name) {
  try {
    await github.rest.issues.addLabels({ owner, repo, issue_number: issueNumber, labels: [name] })
  } catch (error) {
    if (httpStatus(error) !== 404) throw error
    const spec = LABEL_SPEC[name] || { color: 'FBCA04', description: name }
    throw new Error(
      `Label '${name}' does not exist. Create it once: gh label create ${name} --color ${spec.color} --description ${JSON.stringify(spec.description)}`,
    )
  }
}

async function removeLabel(github, owner, repo, issueNumber, name) {
  try {
    await github.rest.issues.removeLabel({ owner, repo, issue_number: issueNumber, name })
  } catch (error) {
    if (httpStatus(error) !== 404) throw error
  }
}

async function readMergeability(github, owner, repo, number, sleep, attempts) {
  let pull
  for (let attempt = 1; attempt <= attempts; attempt++) {
    const response = await github.rest.pulls.get({ owner, repo, pull_number: number })
    pull = response.data
    const classified = classifyMergeable(pull)
    if (classified.conflict !== 'UNKNOWN' || attempt === attempts) {
      return { pull, ...classified }
    }
    await sleep(2000)
  }
  return { pull, ...classifyMergeable(pull) }
}

async function readCi(github, owner, repo, sha) {
  try {
    const runs = []
    for (let page = 1; page <= 10; page++) {
      const { data } = await github.rest.checks.listForRef({ owner, repo, ref: sha, per_page: 100, page })
      const batch = data.check_runs || []
      runs.push(...batch)
      if (batch.length < 100) break
    }
    return ciRollup(runs)
  } catch (error) {
    if (httpStatus(error) === 403) return 'unavailable'
    throw error
  }
}

function docUrl(owner, repo) {
  const server = process.env.GITHUB_SERVER_URL || 'https://github.com'
  return `${server}/${owner}/${repo}/blob/${TRUNK}/docs/merging.md`
}

async function applyStacked({ github, core, owner, repo, docs, number, baseRef, failOnMerged }) {
  if (baseRef === TRUNK) {
    await removeLabel(github, owner, repo, number, LABELS.stacked)
    await syncComment(github, {
      owner,
      repo,
      issueNumber: number,
      marker: MARKERS.stacked,
      body: renderStackedClear(docs),
      create: false,
    })
    core.info(`#${number} base is ${TRUNK}`)
    return { failure: null, stackNote: null, number }
  }
  const candidates = await listAll(github.rest.pulls.list, {
    owner,
    repo,
    state: 'all',
    head: `${owner}:${baseRef}`,
  })
  const decision = decideBase({ baseRef, trunk: TRUNK, candidates })
  await addLabel(github, owner, repo, number, LABELS.stacked)
  await syncComment(github, {
    owner,
    repo,
    issueNumber: number,
    marker: MARKERS.stacked,
    body: renderStacked({ number, baseRef, decision, docUrl: docs }),
    create: true,
  })
  const stackNote = decision.parent
    ? `child of #${decision.parent.number}${decision.how && decision.how !== 'open' ? ` (${decision.how})` : ''}`
    : null
  if (!decision.fail) {
    core.info(`#${number} is stacked on ${baseRef}`)
    return { failure: null, stackNote, number }
  }
  const message = failMessage({ number, baseRef, decision })
  if (failOnMerged) core.setFailed(message)
  else core.warning(message)
  return { failure: failOnMerged ? message : null, stackNote, number }
}

async function checkBase({ github, context, core, owner, repo, docs }) {
  const current = context.payload && context.payload.pull_request
  if (!current) throw new Error('pull_request payload is missing')
  return applyStacked({
    github,
    core,
    owner,
    repo,
    docs,
    number: current.number,
    baseRef: current.base.ref,
    failOnMerged: true,
  })
}

async function applyConflictState({ github, core, owner, repo, docs, pull }) {
  if (pull.conflict === 'UNKNOWN') {
    core.warning(`#${pull.number} mergeable state is still unknown; leaving the needs-rebase label unchanged`)
    return
  }
  if (pull.conflict === 'CONFLICTING') {
    await addLabel(github, owner, repo, pull.number, LABELS.needsRebase)
    await syncComment(github, {
      owner,
      repo,
      issueNumber: pull.number,
      marker: MARKERS.conflicts,
      body: renderConflict({ baseRef: pull.baseRef, mergeableState: pull.mergeableState, docUrl: docs, resolved: false }),
      create: true,
    })
    core.info(`#${pull.number} CONFLICTING`)
    return
  }
  await removeLabel(github, owner, repo, pull.number, LABELS.needsRebase)
  await syncComment(github, {
    owner,
    repo,
    issueNumber: pull.number,
    marker: MARKERS.conflicts,
    body: renderConflict({ baseRef: pull.baseRef, mergeableState: pull.mergeableState, docUrl: docs, resolved: true }),
    create: false,
  })
  core.info(`#${pull.number} ${pull.mergeableState}; needs-rebase removed`)
}

async function run(options) {
  const github = options.github
  const context = options.context
  const core = options.core
  const sleep = options.sleep || delay
  const attempts = options.attempts || 5
  const owner = context.repo.owner
  const repo = context.repo.repo
  const docs = docUrl(owner, repo)
  const action = context.payload && context.payload.action
  let failure = null
  let currentStack = null
  if (context.eventName === 'pull_request' && action !== 'closed') {
    currentStack = await checkBase({ github, context, core, owner, repo, docs })
    failure = currentStack.failure
  }

  const listed = await listAll(github.rest.pulls.list, { owner, repo, state: 'open' })
  const detailed = []
  await pool(listed, 4, async (pull) => {
    const read = await readMergeability(github, owner, repo, pull.number, sleep, attempts)
    const ci = await readCi(github, owner, repo, read.pull.head.sha)
    detailed.push(
      normalize(read.pull, {
        conflict: read.conflict,
        mergeableState: read.mergeableState,
        ci,
      }),
    )
  })

  if (refreshesStackedBases(context.eventName, action)) {
    for (const pull of detailed) {
      const stacked = await applyStacked({
        github,
        core,
        owner,
        repo,
        docs,
        number: pull.number,
        baseRef: pull.baseRef,
        failOnMerged: false,
      })
      pull.stackNote = stacked.stackNote
    }
  } else if (currentStack && currentStack.stackNote) {
    const current = detailed.find((pull) => pull.number === currentStack.number)
    if (current) current.stackNote = currentStack.stackNote
  }

  if (updatesConflictLabels(context.eventName)) {
    for (const pull of detailed) {
      await applyConflictState({ github, core, owner, repo, docs, pull })
    }
  }

  const ordered = suggestOrder(detailed)
  const body = renderMergeOrder(ordered, docs)
  for (const pull of ordered) {
    await syncComment(github, {
      owner,
      repo,
      issueNumber: pull.number,
      marker: MARKERS.order,
      body,
      create: true,
    })
  }

  if (failure) {
    core.summary.addRaw(`**Base check failed.** ${failure}`, true)
  }
  core.summary.addHeading('Merge order')
  core.summary.addRaw(body, true)
  await core.summary.write()
  return { ordered, failure }
}

module.exports = {
  TRUNK,
  MARKERS,
  LABELS,
  updatesConflictLabels,
  refreshesStackedBases,
  BOT_LOGIN,
  isInfra,
  suggestOrder,
  decideBase,
  classifyMergeable,
  ciRollup,
  failMessage,
  renderStacked,
  renderConflict,
  renderMergeOrder,
  commentPlan,
  run,
}
