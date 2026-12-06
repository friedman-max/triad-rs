'use strict'

const assert = require('node:assert/strict')
const test = require('node:test')
const hygiene = require('./pr-hygiene.cjs')

function pull(fields) {
  return {
    number: fields.number,
    title: fields.title,
    url: `https://github.com/justhamade/triad-rs/pull/${fields.number}`,
    createdAt: fields.createdAt,
    baseRef: fields.baseRef,
    headRef: fields.headRef,
    draft: Boolean(fields.draft),
    author: fields.author || 'octocat',
    labels: fields.labels || [],
    conflict: fields.conflict || 'MERGEABLE',
    mergeableState: fields.mergeableState || 'clean',
    ci: fields.ci || 'passing',
  }
}

test('conflict labels are refreshed on push, schedule, and manual runs', () => {
  assert.equal(hygiene.updatesConflictLabels('push'), true)
  assert.equal(hygiene.updatesConflictLabels('schedule'), true)
  assert.equal(hygiene.updatesConflictLabels('workflow_dispatch'), true)
  assert.equal(hygiene.updatesConflictLabels('pull_request'), false)
  assert.equal(hygiene.updatesConflictLabels('workflow_run'), false)
  assert.equal(hygiene.refreshesStackedBases('push'), true)
  assert.equal(hygiene.refreshesStackedBases('schedule'), true)
  assert.equal(hygiene.refreshesStackedBases('workflow_dispatch'), true)
  assert.equal(hygiene.refreshesStackedBases('workflow_run'), true)
  assert.equal(hygiene.refreshesStackedBases('pull_request', 'closed'), true)
  assert.equal(hygiene.refreshesStackedBases('pull_request', 'opened'), false)
})

test('dependency and CI pulls come before older features', () => {
  const ordered = hygiene.suggestOrder([
    pull({
      number: 10,
      title: 'feat: accounts',
      createdAt: '2026-12-01T00:00:00Z',
      baseRef: 'main',
      headRef: 'feat',
    }),
    pull({
      number: 12,
      title: 'build(deps): bump the cargo group',
      createdAt: '2026-12-03T00:00:00Z',
      baseRef: 'main',
      headRef: 'dependabot/cargo/time',
      author: 'dependabot[bot]',
    }),
  ])
  assert.deepEqual(
    ordered.map((item) => item.number),
    [12, 10],
  )
  assert.equal(ordered[0].infra, true)
  assert.equal(ordered[1].infra, false)
})

test('a stack parent comes before its child, including an older child and a CI child', () => {
  const ordered = hygiene.suggestOrder([
    pull({
      number: 2,
      title: 'feat: child',
      createdAt: '2026-12-01T00:00:00Z',
      baseRef: 'parent-branch',
      headRef: 'child-branch',
    }),
    pull({
      number: 1,
      title: 'feat: parent',
      createdAt: '2026-12-02T00:00:00Z',
      baseRef: 'main',
      headRef: 'parent-branch',
    }),
    pull({
      number: 3,
      title: 'ci: fix the parent workflow',
      createdAt: '2026-12-03T00:00:00Z',
      baseRef: 'parent-branch',
      headRef: 'ci-on-parent',
    }),
  ])
  assert.deepEqual(
    ordered.map((item) => item.number),
    [1, 3, 2],
  )
  assert.equal(ordered[1].parent, 1)
  assert.equal(ordered[2].parent, 1)
})

test('an independent dependency pull is suggested before a feature that is a stack parent', () => {
  const ordered = hygiene.suggestOrder([
    pull({
      number: 36,
      title: 'feat: pawtrace',
      createdAt: '2026-12-01T00:00:00Z',
      baseRef: 'main',
      headRef: 'claude/happy-turing-xoxq1r',
    }),
    pull({
      number: 47,
      title: 'feat: explorer',
      createdAt: '2026-12-02T00:00:00Z',
      baseRef: 'claude/happy-turing-xoxq1r',
      headRef: 'cursor/triad-explorer-41',
    }),
    pull({
      number: 49,
      title: 'ci(deps): bump the github-actions group',
      createdAt: '2026-12-04T00:00:00Z',
      baseRef: 'main',
      headRef: 'dependabot/github_actions/checkout',
      labels: ['dependencies', 'github_actions'],
    }),
  ])
  assert.deepEqual(
    ordered.map((item) => item.number),
    [49, 36, 47],
  )
})

test('older features keep their relative order, and a cycle still finishes', () => {
  const features = hygiene.suggestOrder([
    pull({ number: 8, title: 'feat: newer', createdAt: '2026-12-08T00:00:00Z', baseRef: 'main', headRef: 'newer' }),
    pull({ number: 4, title: 'feat: older', createdAt: '2026-12-04T00:00:00Z', baseRef: 'main', headRef: 'older' }),
  ])
  assert.deepEqual(
    features.map((item) => item.number),
    [4, 8],
  )

  const cycle = hygiene.suggestOrder([
    pull({ number: 1, title: 'feat: a', createdAt: '2026-12-01T00:00:00Z', baseRef: 'b', headRef: 'a' }),
    pull({ number: 2, title: 'feat: b', createdAt: '2026-12-02T00:00:00Z', baseRef: 'a', headRef: 'b' }),
  ])
  assert.equal(cycle.length, 2)
})

test('a pull request based on its own head is not its own parent', () => {
  const ordered = hygiene.suggestOrder([
    pull({ number: 5, title: 'feat: loop', createdAt: '2026-12-01T00:00:00Z', baseRef: 'loop', headRef: 'loop' }),
  ])
  assert.equal(ordered[0].parent, null)
})

test('infra detection matches dependabot, renovate, labels, and ci or build titles', () => {
  assert.equal(hygiene.isInfra(pull({ number: 1, title: 'feat: x', createdAt: 't', baseRef: 'main', headRef: 'a', author: 'dependabot[bot]' })), true)
  assert.equal(hygiene.isInfra(pull({ number: 1, title: 'chore: notes', createdAt: 't', baseRef: 'main', headRef: 'renovate/rust', author: 'renovate[bot]' })), true)
  assert.equal(hygiene.isInfra(pull({ number: 1, title: 'chore(deps): bump time', createdAt: 't', baseRef: 'main', headRef: 'deps' })), true)
  assert.equal(hygiene.isInfra(pull({ number: 1, title: 'ci: pin actions', createdAt: 't', baseRef: 'main', headRef: 'pin' })), true)
  assert.equal(hygiene.isInfra(pull({ number: 1, title: 'feat: ci helper', createdAt: 't', baseRef: 'main', headRef: 'helper' })), false)
  assert.equal(hygiene.isInfra(pull({ number: 1, title: 'fix: ci flake', createdAt: 't', baseRef: 'main', headRef: 'flake' })), false)
})

test('decideBase fails only when every pull request for that head is merged or closed', () => {
  assert.deepEqual(hygiene.decideBase({ baseRef: 'main', trunk: 'main', candidates: [] }), {
    stacked: false,
    fail: false,
    parent: null,
    how: null,
  })
  const open = hygiene.decideBase({
    baseRef: 'feature',
    trunk: 'main',
    candidates: [
      { number: 36, state: 'closed', merged_at: '2026-12-05T21:15:53Z' },
      { number: 60, state: 'open', merged_at: null },
    ],
  })
  assert.equal(open.fail, false)
  assert.equal(open.parent.number, 60)

  const merged = hygiene.decideBase({
    baseRef: 'claude/happy-turing-xoxq1r',
    trunk: 'main',
    candidates: [{ number: 36, state: 'closed', merged_at: '2026-12-05T21:15:53Z' }],
  })
  assert.equal(merged.fail, true)
  assert.equal(merged.how, 'merged')
  assert.match(hygiene.failMessage({ number: 47, baseRef: 'claude/happy-turing-xoxq1r', decision: merged }), /already merged/)
  assert.match(
    hygiene.failMessage({ number: 47, baseRef: 'claude/happy-turing-xoxq1r', decision: merged }),
    /gh pr edit 47 --base main/,
  )

  const closed = hygiene.decideBase({
    baseRef: 'abandoned',
    trunk: 'main',
    candidates: [{ number: 9, state: 'closed', merged_at: null }],
  })
  assert.equal(closed.how, 'closed')
  assert.match(hygiene.failMessage({ number: 10, baseRef: 'abandoned', decision: closed }), /already closed/)

  const missing = hygiene.decideBase({ baseRef: 'local-only', trunk: 'main', candidates: [] })
  assert.equal(missing.stacked, true)
  assert.equal(missing.fail, false)
})

test('classifyMergeable maps dirty and null the way the GitHub API does', () => {
  assert.equal(hygiene.classifyMergeable({ mergeable: false, mergeable_state: 'dirty' }).conflict, 'CONFLICTING')
  assert.equal(hygiene.classifyMergeable({ mergeable: true, mergeable_state: 'dirty' }).conflict, 'CONFLICTING')
  assert.equal(hygiene.classifyMergeable({ mergeable: true, mergeable_state: 'clean' }).conflict, 'MERGEABLE')
  assert.equal(hygiene.classifyMergeable({ mergeable: true, mergeable_state: 'behind' }).conflict, 'MERGEABLE')
  assert.equal(hygiene.classifyMergeable({ mergeable: null, mergeable_state: 'unknown' }).conflict, 'UNKNOWN')
  assert.equal(hygiene.classifyMergeable({ mergeable: true, mergeable_state: 'unknown' }).conflict, 'UNKNOWN')
  assert.equal(hygiene.ciRollup([]), 'none')
  assert.equal(hygiene.ciRollup([{ status: 'completed', conclusion: 'success' }]), 'passing')
  assert.equal(hygiene.ciRollup([{ status: 'completed', conclusion: 'failure' }]), 'failing')
  assert.equal(hygiene.ciRollup([{ status: 'in_progress', conclusion: null }]), 'pending')
})

function botComment(id, body) {
  return { id, body, user: { login: hygiene.BOT_LOGIN } }
}

test('commentPlan updates one bot comment and leaves a human quote alone', () => {
  const marker = hygiene.MARKERS.order
  const created = hygiene.commentPlan([], marker, 'hello')
  assert.equal(created.action, 'create')
  assert.equal(created.body, `${marker}\nhello\n`)
  const again = hygiene.commentPlan([botComment(7, created.body)], marker, 'hello')
  assert.equal(again.action, 'keep')
  const human = { id: 3, body: `${marker}\nquoted\n`, user: { login: 'octocat' } }
  const changed = hygiene.commentPlan(
    [human, botComment(7, created.body), botComment(8, `${marker}\nold\n`)],
    marker,
    'next',
  )
  assert.equal(changed.action, 'update')
  assert.equal(changed.commentId, 7)
  assert.deepEqual(changed.deleteIds, [8])
  const quoted = hygiene.commentPlan([human], marker, 'hello')
  assert.equal(quoted.action, 'create')
  assert.deepEqual(quoted.deleteIds, [])
})

function apiPull(fields) {
  return {
    number: fields.number,
    title: fields.title,
    html_url: `https://github.com/justhamade/triad-rs/pull/${fields.number}`,
    created_at: fields.createdAt,
    draft: Boolean(fields.draft),
    state: fields.state || 'open',
    merged_at: fields.merged_at || null,
    base: { ref: fields.baseRef },
    head: { ref: fields.headRef, sha: fields.sha || `sha-${fields.number}` },
    user: { login: fields.author || 'octocat' },
    labels: (fields.labels || []).map((name) => ({ name })),
    mergeable: fields.mergeable,
    mergeable_state: fields.mergeableState,
  }
}

function fakeGitHub(seed) {
  const state = {
    comments: {},
    labels: {},
    definedLabels: new Set(
      Object.prototype.hasOwnProperty.call(seed, 'definedLabels') ? seed.definedLabels : ['stacked', 'needs-rebase'],
    ),
    createdLabels: [],
    nextCommentId: 1,
    created: [],
    updated: [],
    deleted: [],
  }
  for (const [number, bodies] of Object.entries(seed.comments || {})) {
    state.comments[number] = bodies.map((body) => {
      if (typeof body === 'string') {
        return { id: state.nextCommentId++, body, user: { login: 'github-actions[bot]' } }
      }
      return { id: state.nextCommentId++, body: body.body, user: body.user || { login: 'github-actions[bot]' } }
    })
  }
  for (const [number, names] of Object.entries(seed.labels || {})) {
    state.labels[number] = names.slice()
  }
  const opens = seed.opens
  const heads = seed.heads || {}
  const checks = seed.checks || {}
  const rest = {
    pulls: {
      async list(params) {
        if (params.head) {
          const branch = params.head.split(':').slice(1).join(':')
          return { data: heads[branch] || [] }
        }
        if (params.state === 'open') return { data: opens }
        return { data: [] }
      },
      async get(params) {
        const found = opens.find((item) => item.number === params.pull_number)
        if (!found) throw new Error(`missing pull ${params.pull_number}`)
        return { data: found }
      },
    },
    issues: {
      async listComments(params) {
        return { data: state.comments[params.issue_number] || [] }
      },
      async createComment(params) {
        const comment = { id: state.nextCommentId++, body: params.body, user: { login: 'github-actions[bot]' } }
        if (!state.comments[params.issue_number]) state.comments[params.issue_number] = []
        state.comments[params.issue_number].push(comment)
        state.created.push(params.issue_number)
        return { data: comment }
      },
      async updateComment(params) {
        for (const list of Object.values(state.comments)) {
          const comment = list.find((item) => item.id === params.comment_id)
          if (comment) comment.body = params.body
        }
        state.updated.push(params.comment_id)
        return { data: {} }
      },
      async deleteComment(params) {
        for (const key of Object.keys(state.comments)) {
          state.comments[key] = state.comments[key].filter((item) => item.id !== params.comment_id)
        }
        state.deleted.push(params.comment_id)
      },
      async createLabel(params) {
        if (state.definedLabels.has(params.name)) {
          const error = new Error('Validation Failed')
          error.status = 422
          throw error
        }
        state.definedLabels.add(params.name)
        state.createdLabels.push({ name: params.name, color: params.color, description: params.description })
      },
      async addLabels(params) {
        for (const name of params.labels) {
          if (!state.definedLabels.has(name)) {
            const error = new Error('Not Found')
            error.status = 404
            throw error
          }
        }
        if (!state.labels[params.issue_number]) state.labels[params.issue_number] = []
        for (const name of params.labels) {
          if (!state.labels[params.issue_number].includes(name)) state.labels[params.issue_number].push(name)
        }
      },
      async removeLabel(params) {
        const list = state.labels[params.issue_number] || []
        if (!list.includes(params.name)) {
          const error = new Error('Not Found')
          error.status = 404
          throw error
        }
        state.labels[params.issue_number] = list.filter((name) => name !== params.name)
      },
    },
    checks: {
      async listForRef(params) {
        return { data: { check_runs: checks[params.ref] || [] } }
      },
    },
  }
  return { github: { rest }, state }
}

function fakeCore() {
  const summary = {
    chunks: [],
    written: '',
    addHeading(text) {
      this.chunks.push(`# ${text}`)
      return this
    },
    addRaw(text) {
      this.chunks.push(text)
      return this
    },
    async write() {
      this.written = this.chunks.join('\n')
      return this
    },
  }
  return {
    failures: [],
    warnings: [],
    logs: [],
    summary,
    setFailed(message) {
      this.failures.push(message)
    },
    warning(message) {
      this.warnings.push(message)
    },
    info(message) {
      this.logs.push(message)
    },
  }
}

function runWith(seed, event) {
  const { github, state } = fakeGitHub(seed)
  const core = fakeCore()
  const context = {
    eventName: event.name,
    repo: { owner: 'justhamade', repo: 'triad-rs' },
    payload: event.payload || {},
  }
  return hygiene
    .run({ github, context, core, sleep: async () => {}, attempts: 1 })
    .then((result) => ({ result, state, core }))
}

test('a stacked pull request whose parent is already merged fails and comments once', async () => {
  const child = apiPull({
    number: 47,
    title: 'feat: explorer',
    createdAt: '2026-12-05T22:00:00Z',
    baseRef: 'claude/happy-turing-xoxq1r',
    headRef: 'cursor/triad-explorer-41',
    mergeable: true,
    mergeableState: 'clean',
  })
  const parent = apiPull({
    number: 36,
    title: 'feat: pawtrace',
    createdAt: '2026-12-05T20:00:00Z',
    baseRef: 'main',
    headRef: 'claude/happy-turing-xoxq1r',
    state: 'closed',
    merged_at: '2026-12-05T21:15:53Z',
    mergeable: true,
    mergeableState: 'clean',
  })
  const seed = {
    opens: [child],
    heads: { 'claude/happy-turing-xoxq1r': [parent] },
    checks: { 'sha-47': [{ status: 'completed', conclusion: 'success' }] },
  }
  const event = {
    name: 'pull_request',
    payload: { pull_request: { number: 47, base: { ref: 'claude/happy-turing-xoxq1r' } } },
  }
  const first = await runWith(seed, event)
  assert.equal(first.core.failures.length, 1)
  assert.match(first.core.failures[0], /already merged/)
  assert.match(first.core.failures[0], /gh pr edit 47 --base main/)
  assert.deepEqual(first.state.labels[47], ['stacked'])
  assert.equal(first.state.comments[47].filter((comment) => comment.body.includes(hygiene.MARKERS.stacked)).length, 1)
  assert.equal(first.state.comments[47].filter((comment) => comment.body.includes(hygiene.MARKERS.order)).length, 1)
  assert.match(first.core.summary.written, /#47/)
  assert.equal(first.state.labels[47].includes('needs-rebase'), false)

  const second = await runWith(
    { ...seed, comments: commentsOf(first.state), labels: first.state.labels },
    event,
  )
  const stacked = second.state.comments[47].filter((comment) => comment.body.includes(hygiene.MARKERS.stacked))
  const order = second.state.comments[47].filter((comment) => comment.body.includes(hygiene.MARKERS.order))
  assert.equal(stacked.length, 1)
  assert.equal(order.length, 1)
  assert.equal(second.state.created.length, 0)
})

test('a missing label definition fails with the create command', async () => {
  const child = apiPull({
    number: 50,
    title: 'feat: accounts',
    createdAt: '2026-12-05T22:00:00Z',
    baseRef: 'claude/happy-turing-xoxq1r',
    headRef: 'cursor/pawtrace-auth-payment-42',
    mergeable: true,
    mergeableState: 'clean',
  })
  const parent = apiPull({
    number: 36,
    title: 'feat: pawtrace',
    createdAt: '2026-12-05T20:00:00Z',
    baseRef: 'main',
    headRef: 'claude/happy-turing-xoxq1r',
    mergeable: true,
    mergeableState: 'clean',
  })
  await assert.rejects(
    () =>
      runWith(
        { opens: [child, parent], heads: { 'claude/happy-turing-xoxq1r': [parent] }, definedLabels: [] },
        {
          name: 'pull_request',
          payload: { pull_request: { number: 50, base: { ref: 'claude/happy-turing-xoxq1r' } } },
        },
      ),
    /gh label create stacked/,
  )
})

test('a push to main rewrites the stacked comment after the parent is merged', async () => {
  const child = apiPull({
    number: 47,
    title: 'feat: explorer',
    createdAt: '2026-12-05T22:00:00Z',
    baseRef: 'claude/happy-turing-xoxq1r',
    headRef: 'cursor/triad-explorer-41',
    mergeable: true,
    mergeableState: 'clean',
  })
  const parent = apiPull({
    number: 36,
    title: 'feat: pawtrace',
    createdAt: '2026-12-05T20:00:00Z',
    baseRef: 'main',
    headRef: 'claude/happy-turing-xoxq1r',
    state: 'closed',
    merged_at: '2026-12-05T21:15:53Z',
    mergeable: true,
    mergeableState: 'clean',
  })
  const quote = `${hygiene.MARKERS.stacked}\nI am quoting the bot.\n`
  const { state, core } = await runWith(
    {
      opens: [child],
      heads: { 'claude/happy-turing-xoxq1r': [parent] },
      labels: { 47: ['stacked'] },
      comments: {
        47: [
          `${hygiene.MARKERS.stacked}\nThe parent pull request is #36, and it is still open.\n`,
          { body: quote, user: { login: 'octocat' } },
        ],
      },
    },
    { name: 'push' },
  )
  assert.deepEqual(core.failures, [])
  assert.equal(core.warnings.length, 1)
  assert.match(core.warnings[0], /already merged/)
  const stacked = state.comments[47].filter((comment) => comment.user.login === hygiene.BOT_LOGIN && comment.body.includes(hygiene.MARKERS.stacked))
  assert.equal(stacked.length, 1)
  assert.match(stacked[0].body, /already merged/)
  assert.match(stacked[0].body, /gh pr edit 47 --base main/)
  assert.doesNotMatch(stacked[0].body, /still open/)
  const human = state.comments[47].find((comment) => comment.user.login === 'octocat')
  assert.equal(human.body, quote)
  assert.deepEqual(state.labels[47], ['stacked'])
  const order = state.comments[47].find((comment) => comment.body.includes(hygiene.MARKERS.order))
  assert.match(order.body, /child of #36 \(merged\)/)
})

test('an open parent is a warning, and base main clears the stacked label', async () => {
  const child = apiPull({
    number: 50,
    title: 'feat: accounts',
    createdAt: '2026-12-05T22:00:00Z',
    baseRef: 'claude/happy-turing-xoxq1r',
    headRef: 'cursor/pawtrace-auth-payment-42',
    mergeable: true,
    mergeableState: 'clean',
  })
  const parent = apiPull({
    number: 36,
    title: 'feat: pawtrace',
    createdAt: '2026-12-05T20:00:00Z',
    baseRef: 'main',
    headRef: 'claude/happy-turing-xoxq1r',
    mergeable: true,
    mergeableState: 'clean',
  })
  const warned = await runWith(
    { opens: [child, parent], heads: { 'claude/happy-turing-xoxq1r': [parent] } },
    { name: 'pull_request', payload: { pull_request: { number: 50, base: { ref: 'claude/happy-turing-xoxq1r' } } } },
  )
  assert.deepEqual(warned.core.failures, [])
  assert.deepEqual(warned.state.labels[50], ['stacked'])
  assert.match(warned.state.comments[50][0].body, /still open/)

  child.base.ref = 'main'
  const cleared = await runWith(
    {
      opens: [child, parent],
      heads: {},
      comments: commentsOf(warned.state),
      labels: { 50: ['stacked'] },
    },
    { name: 'pull_request', payload: { pull_request: { number: 50, base: { ref: 'main' } } } },
  )
  assert.deepEqual(cleared.state.labels[50], [])
  const stacked = cleared.state.comments[50].filter((comment) => comment.body.includes(hygiene.MARKERS.stacked))
  assert.equal(stacked.length, 1)
  assert.match(stacked[0].body, /Base is `main`/)
})

test('push to main labels CONFLICTING pulls and clears the label when they are clean', async () => {
  const conflicting = apiPull({
    number: 70,
    title: 'feat: conflicts',
    createdAt: '2026-12-01T00:00:00Z',
    baseRef: 'main',
    headRef: 'conflicts',
    mergeable: false,
    mergeableState: 'dirty',
  })
  const clean = apiPull({
    number: 71,
    title: 'feat: clean',
    createdAt: '2026-12-02T00:00:00Z',
    baseRef: 'main',
    headRef: 'clean',
    mergeable: true,
    mergeableState: 'clean',
  })
  const unknown = apiPull({
    number: 72,
    title: 'feat: unknown',
    createdAt: '2026-12-03T00:00:00Z',
    baseRef: 'main',
    headRef: 'unknown',
    mergeable: null,
    mergeableState: 'unknown',
  })
  const { state, core } = await runWith(
    {
      opens: [conflicting, clean, unknown],
      labels: { 71: ['needs-rebase'], 72: ['needs-rebase'] },
      comments: {
        71: [`${hygiene.MARKERS.conflicts}\nold conflict\n`],
      },
      checks: {
        'sha-70': [{ status: 'completed', conclusion: 'failure' }],
        'sha-71': [{ status: 'completed', conclusion: 'success' }],
      },
    },
    { name: 'push' },
  )
  assert.deepEqual(state.labels[70], ['needs-rebase'])
  assert.match(state.comments[70].find((comment) => comment.body.includes(hygiene.MARKERS.conflicts)).body, /CONFLICTING/)
  assert.deepEqual(state.labels[71], [])
  assert.match(state.comments[71].find((comment) => comment.body.includes(hygiene.MARKERS.conflicts)).body, /Conflicts are cleared/)
  assert.deepEqual(state.labels[72], ['needs-rebase'])
  assert.equal(core.warnings.length, 1)
  const order = state.comments[70].find((comment) => comment.body.includes(hygiene.MARKERS.order)).body
  assert.match(order, /\| 1 \| \[#70/)
  assert.match(order, /CONFLICTING/)
  assert.match(order, /failing/)
  const again = await runWith(
    { opens: [conflicting, clean, unknown], labels: state.labels, comments: commentsOf(state) },
    { name: 'push' },
  )
  assert.equal(again.state.created.length, 0)
  assert.equal(again.state.comments[70].filter((comment) => comment.body.includes(hygiene.MARKERS.order)).length, 1)
})

test('a pull_request run reports conflicts in the summary and does not add needs-rebase', async () => {
  const conflicting = apiPull({
    number: 80,
    title: 'feat: dirty',
    createdAt: '2026-12-01T00:00:00Z',
    baseRef: 'main',
    headRef: 'dirty',
    mergeable: false,
    mergeableState: 'dirty',
  })
  const { state, core } = await runWith(
    { opens: [conflicting] },
    { name: 'pull_request', payload: { pull_request: { number: 80, base: { ref: 'main' } } } },
  )
  assert.equal(state.labels[80], undefined)
  assert.equal(state.comments[80].some((comment) => comment.body.includes(hygiene.MARKERS.conflicts)), false)
  assert.match(core.summary.written, /CONFLICTING/)
})

test('duplicate merge-order comments collapse to one', async () => {
  const only = apiPull({
    number: 3,
    title: 'feat: one',
    createdAt: '2026-12-01T00:00:00Z',
    baseRef: 'main',
    headRef: 'one',
    mergeable: true,
    mergeableState: 'clean',
  })
  const { state } = await runWith(
    {
      opens: [only],
      comments: {
        3: [`${hygiene.MARKERS.order}\nfirst\n`, `${hygiene.MARKERS.order}\nsecond\n`],
      },
    },
    { name: 'schedule' },
  )
  const order = state.comments[3].filter((comment) => comment.body.includes(hygiene.MARKERS.order))
  assert.equal(order.length, 1)
  assert.equal(state.deleted.length, 1)
})

function commentsOf(state) {
  const comments = {}
  for (const [number, list] of Object.entries(state.comments)) {
    comments[number] = list.map((comment) => comment.body)
  }
  return comments
}
