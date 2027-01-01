const test = require('node:test')
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const { createHash } = require('node:crypto')
const { publish, verifyCandidate } = require('./publish.cjs')

// 只模拟本地发布状态，不发起网络请求
const hash = bytes => createHash('sha256').update(bytes).digest('hex')
const architectures = [
  { key: 'x64', target: 'x86_64-pc-windows-msvc' },
  { key: 'arm64', target: 'aarch64-pc-windows-msvc' },
]
const kinds = ['static-portable', 'dynamic-portable']

function fixture(t) {
  const target = path.resolve(__dirname, '../../../target')
  fs.mkdirSync(target, { recursive: true })
  const root = fs.mkdtempSync(path.join(target, 'publish-'))
  t.after(() => fs.rmSync(root, { recursive: true }))
  const candidate = path.join(root, 'candidate')
  const version = '2026.12.14.1'
  const ctx = {
    ref: `refs/tags/v${version}`,
    sha: 'a'.repeat(40), runId: 17, runNumber: 7, eventName: 'push',
    repo: { owner: 'local', repo: 'test' },
  }
  const env = { RUNNER_TEMP: root, BUILD_ATTEMPT: '1' }
  const dirs = {}
  for (const arch of architectures) {
    const dir = path.join(candidate, arch.key)
    fs.mkdirSync(dir, { recursive: true })
    dirs[arch.key] = dir
    const packages = kinds.map(kind => {
      const name = `CasureaTools-${version}-windows-${arch.key}-${kind}.zip`
      const data = Buffer.from(`${arch.key}-${kind}`)
      fs.writeFileSync(path.join(dir, name), data)
      return {
        name, kind, arch: arch.key, target: arch.target, size: data.length, sha256: hash(data),
        crt: kind.startsWith('static') ? 'static' : 'dynamic',
        checks: { pe_machine_gui: true, version: true, crt: true, extraction: true, self_check: true },
        image_capabilities: { passed: true }, api_capabilities: { passed: true },
      }
    })
    const manifest = {
      version, channel: 'release', packages, commit: ctx.sha, source_ref: ctx.ref,
      run_id: ctx.runId, run_attempt: 1, run_number: ctx.runNumber,
      arch: arch.key, target: arch.target, toolchain: `rustc 1.100.1 (${arch.key})`,
    }
    const manifestData = Buffer.from(JSON.stringify(manifest))
    const sumsData = Buffer.from(packages.map(p => `${p.sha256}  ${p.name}\n`).join(''))
    fs.writeFileSync(path.join(dir, 'manifest.json'), manifestData)
    fs.writeFileSync(path.join(dir, 'SHA256SUMS'), sumsData)
    const digestFiles = Object.fromEntries([
      ...packages.map(p => [p.name, p.sha256]),
      ['manifest.json', hash(manifestData)],
      ['SHA256SUMS', hash(sumsData)],
    ])
    fs.writeFileSync(path.join(dir, 'digest.json'), JSON.stringify({
      arch: arch.key, version, files: digestFiles,
    }))
  }

  const state = { assets: [], releases: [], head: ctx.sha, contents: {} }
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
          state.contents[name] = data
          state.assets.push({ id: name, name, size: data.length, digest: `sha256:${hash(data)}`, state: 'uploaded' })
        },
      },
    },
  }
  return {
    ctx, env, state, candidate, dirs, version,
    run: () => publish(github, ctx, env, (...args) => {
      assert.equal(args[0], 'log')
      assert.equal(args[1], '--format=* %s (%h)')
      return '* feat(render): 支持多显卡选择和逐卡后端探测，将顶点变换移至 GPU (d99e36e)'
    }),
  }
}

test('附件被修改或所属运行不匹配时拒绝发布', t => {
  const { ctx, env, dirs, version } = fixture(t)
  const { files } = verifyCandidate(ctx, env)
  assert.equal(files.length, 6)
  assert.throws(() => verifyCandidate({ ...ctx, runId: 7 }, env))
  fs.writeFileSync(path.join(dirs.arm64, `CasureaTools-${version}-windows-arm64-static-portable.zip`), '损坏')
  assert.throws(() => verifyCandidate(ctx, env))
})

test('缺少架构、额外架构、缺少包或跨架构来源不一致时拒绝发布', t => {
  {
    const { ctx, env, candidate } = fixture(t)
    fs.rmSync(path.join(candidate, 'arm64'), { recursive: true })
    assert.throws(() => verifyCandidate(ctx, env))
  }
  {
    const { ctx, env, candidate } = fixture(t)
    fs.mkdirSync(path.join(candidate, 'x86'))
    assert.throws(() => verifyCandidate(ctx, env))
  }
  {
    const { ctx, env, dirs } = fixture(t)
    const manifestPath = path.join(dirs.arm64, 'manifest.json')
    const manifest = JSON.parse(fs.readFileSync(manifestPath))
    manifest.packages = manifest.packages.filter(pkg => pkg.kind === 'static-portable')
    fs.writeFileSync(manifestPath, JSON.stringify(manifest))
    assert.throws(() => verifyCandidate(ctx, env))
  }
  {
    const { ctx, env, dirs } = fixture(t)
    const manifestPath = path.join(dirs.arm64, 'manifest.json')
    const manifest = JSON.parse(fs.readFileSync(manifestPath))
    manifest.packages[1] = { ...manifest.packages[0] }
    fs.writeFileSync(manifestPath, JSON.stringify(manifest))
    assert.throws(() => verifyCandidate(ctx, env))
  }
  {
    const { ctx, env, dirs } = fixture(t)
    const manifestPath = path.join(dirs.arm64, 'manifest.json')
    const manifest = JSON.parse(fs.readFileSync(manifestPath))
    manifest.packages[0].arch = 'x64'
    fs.writeFileSync(manifestPath, JSON.stringify(manifest))
    assert.throws(() => verifyCandidate(ctx, env))
  }
  {
    const { ctx, env, dirs } = fixture(t)
    const manifestPath = path.join(dirs.arm64, 'manifest.json')
    const manifest = JSON.parse(fs.readFileSync(manifestPath))
    manifest.commit = 'b'.repeat(40)
    const manifestData = Buffer.from(JSON.stringify(manifest))
    fs.writeFileSync(manifestPath, manifestData)
    const digestPath = path.join(dirs.arm64, 'digest.json')
    const digest = JSON.parse(fs.readFileSync(digestPath))
    digest.files['manifest.json'] = hash(manifestData)
    fs.writeFileSync(digestPath, JSON.stringify(digest))
    assert.throws(() => verifyCandidate(ctx, env))
  }
  {
    const { ctx, env, dirs } = fixture(t)
    const digestPath = path.join(dirs.x64, 'digest.json')
    const digest = JSON.parse(fs.readFileSync(digestPath))
    digest.files['manifest.json'] = '0'.repeat(64)
    fs.writeFileSync(digestPath, JSON.stringify(digest))
    assert.throws(() => verifyCandidate(ctx, env))
  }
})

test('候选目录混入旧版单文件包时拒绝发布', t => {
  const { ctx, env, dirs, version } = fixture(t)
  fs.writeFileSync(path.join(dirs.x64, `CasureaTools-${version}-windows-x64-static-single.zip`), '旧版')
  assert.throws(() => verifyCandidate(ctx, env))
})

test('拒绝分支、非版本标签和非正式渠道的附件', t => {
  const { ctx, env, dirs } = fixture(t)
  for (const ref of ['refs/heads/main', 'refs/tags/v1', 'refs/tags/2026.12.14.1-test']) {
    assert.throws(() => verifyCandidate({ ...ctx, ref }, env))
  }
  const file = path.join(dirs.x64, 'manifest.json')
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
    `CasureaTools-${version}-windows-arm64-dynamic-portable.zip`,
    `CasureaTools-${version}-windows-arm64-static-portable.zip`,
    `CasureaTools-${version}-windows-x64-dynamic-portable.zip`,
    `CasureaTools-${version}-windows-x64-static-portable.zip`,
    'SHA256SUMS', 'manifest.json',
  ])
  state.head = 'b'.repeat(40)
  await assert.rejects(run(), /正式标签已移动/)
})

test('聚合清单与校验和包含四个便携包和两个架构', async t => {
  const { state, run } = fixture(t)
  await run()
  const manifest = JSON.parse(state.contents['manifest.json'].toString())
  assert.deepEqual(manifest.architectures.map(entry => entry.arch).sort(), ['arm64', 'x64'])
  assert.deepEqual(manifest.packages.map(pkg => pkg.arch).sort(), ['arm64', 'arm64', 'x64', 'x64'])
  assert.equal(manifest.packages.length, 4)
  const lines = state.contents['SHA256SUMS'].toString().trimEnd().split('\n')
  assert.equal(lines.length, 4)
  assert.deepEqual(lines.map(line => line.split('  ')[1]).sort(), manifest.packages.map(pkg => pkg.name).sort())
})

test('发布说明使用 GitHub 可识别的提交标题和短哈希格式', async t => {
  const { state, run } = fixture(t)
  await run()
  assert.match(state.releases[0].body, /\* feat\(render\): 支持多显卡选择和逐卡后端探测，将顶点变换移至 GPU \(d99e36e\)/)
})
