const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')
const { publish, verifyCandidate } = require('./publish.cjs')

// 只模拟本地发布状态，不发起网络请求
const hash = bytes => createHash('sha256').update(bytes).digest('hex')

function fixture(t) {
  const target = path.resolve(__dirname, '../../../target')
  fs.mkdirSync(target, { recursive: true })
  const root = fs.mkdtempSync(path.join(target, 'publish-'))
  t.after(() => fs.rmSync(root, { recursive: true }))
  const dir = path.join(root, 'candidate')
  fs.mkdirSync(dir)
  const version = '2026.12.14.1'
  const ctx = {
    ref: `refs/tags/v${version}`,
    sha: 'a'.repeat(40), runId: 17, runNumber: 7, eventName: 'push',
    repo: { owner: 'local', repo: 'test' },
  }
  const env = { RUNNER_TEMP: root, BUILD_ATTEMPT: '1' }
  const packages = ['static-portable', 'dynamic-portable'].map(kind => {
    const name = `CasureaTools-${version}-windows-x64-${kind}.zip`
    const data = Buffer.from(kind)
    fs.writeFileSync(path.join(dir, name), data)
    return { name, size: data.length, sha256: hash(data) }
  })
  fs.writeFileSync(path.join(dir, 'manifest.json'), JSON.stringify({
    version, channel: 'release', packages, commit: ctx.sha, source_ref: ctx.ref,
    run_id: ctx.runId, run_attempt: 1,
  }))
  fs.writeFileSync(path.join(dir, 'SHA256SUMS'), packages.map(p => `${p.sha256}  ${p.name}\n`).join(''))

  const state = { assets: [], releases: [], head: ctx.sha }
  const github = {
    paginate: method => method(),
    rest: {
      repos: {
        getCommit: () => ({ data: { sha: state.head } }),
        listReleases: () => state.releases,
        createRelease: params => {
          state.releases.push({ ...params, id: 11 })
          return { data: state.releases.at(-1) }
        },
        getRelease: () => ({ data: state.releases[0] }),
        updateRelease: params => Object.assign(state.releases.find(r => r.id === params.release_id), params),
        listReleaseAssets: () => [...state.assets],
        deleteReleaseAsset: asset => { state.assets = state.assets.filter(a => a.id !== asset.asset_id) },
        uploadReleaseAsset: ({ name, data }) => {
          if (state.fail === name) throw new Error('上传中断')
          if (state.moveDuringUpload) state.head = 'b'.repeat(40)
          state.assets.push({ id: name, name, size: data.length, digest: `sha256:${hash(data)}`, state: 'uploaded' })
        },
      },
    },
  }
  return {
    ctx, env, state, dir, version,
    run: () => publish(github, ctx, env, (...args) => {
      assert.equal(args[0], 'log')
      assert.equal(args[1], '--format=* %s (%h)')
      return '* feat(render): 支持多显卡选择和逐卡后端探测，将顶点变换移至 GPU (d99e36e)'
    }),
  }
}

test('附件被修改或所属运行不匹配时拒绝发布', t => {
  const { ctx, env, dir } = fixture(t)
  const { files } = verifyCandidate(ctx, env)
  assert.throws(() => verifyCandidate({ ...ctx, runId: 7 }, env))
  fs.writeFileSync(path.join(dir, files[0].name), '损坏')
  assert.throws(() => verifyCandidate(ctx, env))
})

test('候选目录混入旧版单文件包时拒绝发布', t => {
  const { ctx, env, dir, version } = fixture(t)
  fs.writeFileSync(path.join(dir, `CasureaTools-${version}-windows-x64-static-single.zip`), '旧版')
  assert.throws(() => verifyCandidate(ctx, env))
})

test('拒绝分支、非版本标签和非正式渠道的附件', t => {
  const { ctx, env, dir } = fixture(t)
  for (const ref of ['refs/heads/main', 'refs/tags/v1', 'refs/tags/2026.12.14.1-test']) {
    assert.throws(() => verifyCandidate({ ...ctx, ref }, env))
  }
  const file = path.join(dir, 'manifest.json')
  const manifest = JSON.parse(fs.readFileSync(file))
  fs.writeFileSync(file, JSON.stringify({ ...manifest, channel: 'local' }))
  assert.throws(() => verifyCandidate(ctx, env))
})

test('同一版本使用不同前缀的标签时不允许再次发布', async t => {
  const { state, run } = fixture(t)
  state.releases.push({ tag_name: '2026.12.14.1', prerelease: false })
  await assert.rejects(run(), /同一版本已有其他标签/)
  assert.equal(state.releases.length, 1)
  assert.equal(state.assets.length, 0)
})

test('上传期间正式标签被移动时保留草稿', async t => {
  const { state, run } = fixture(t)
  state.moveDuringUpload = true
  await assert.rejects(run(), /正式标签已移动/)
  assert.equal(state.releases[0].draft, true)
  assert.match(state.releases[0].body, /更新失败/)
})

test('正式版只修复同提交的未完成草稿，不移动标签或覆盖成功附件', async t => {
  const { state, run, version } = fixture(t)
  state.fail = 'manifest.json'
  await assert.rejects(run(), /上传中断/)
  assert.equal(state.releases[0].draft, true)
  state.assets.push({ id: 'obsolete', name: `CasureaTools-${version}-windows-x64-static-single.zip` })
  state.fail = null
  await run()
  assert.equal(state.releases[0].draft, false)
  assert.equal(state.releases[0].prerelease, false)
  const first = state.assets[0]
  await run()
  assert.equal(state.assets[0], first)
  assert.deepEqual(state.assets.map(asset => asset.name).sort(), [
    `CasureaTools-${version}-windows-x64-dynamic-portable.zip`,
    `CasureaTools-${version}-windows-x64-static-portable.zip`,
    'SHA256SUMS', 'manifest.json',
  ])
  state.head = 'b'.repeat(40)
  await assert.rejects(run(), /正式标签已移动/)
})

test('发布说明使用 GitHub 可识别的提交标题和短哈希格式', async t => {
  const { state, run } = fixture(t)
  await run()
  assert.match(state.releases[0].body, /\* feat\(render\): 支持多显卡选择和逐卡后端探测，将顶点变换移至 GPU \(d99e36e\)/)
})
