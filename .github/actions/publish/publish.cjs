const assert = require('node:assert/strict')
const { createHash } = require('node:crypto')
const { execFileSync } = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')

const architectures = [
  { key: 'x64', target: 'x86_64-pc-windows-msvc' },
  { key: 'arm64', target: 'aarch64-pc-windows-msvc' },
]
const kinds = [
  { kind: 'static-portable', crt: 'static' },
  { kind: 'dynamic-portable', crt: 'dynamic' },
]
const sha256 = data => createHash('sha256').update(data).digest('hex')
const versionOf = tag => tag.replace(/^[vV]/, '')

// 正式日期、各段范围由 Rust 打包入口统一校验，发布前再逐项核对同一份清单
function verifyCandidate(context, env) {
  const root = path.join(env.RUNNER_TEMP, 'candidate')
  assert.equal(context.eventName, 'push')
  assert.match(context.ref, /^refs\/tags\/[vV]?\d+\.\d+\.\d+\.\d+$/)
  const version = versionOf(context.ref.slice('refs/tags/'.length))
  assert.deepEqual(
    fs.readdirSync(root).sort(),
    architectures.map(arch => arch.key).sort(),
  )
  let common = null
  const packages = []
  const files = []
  const architectureEntries = []
  for (const arch of architectures) {
    const dir = path.join(root, arch.key)
    const load = name => fs.readFileSync(path.join(dir, name))
    const manifest = JSON.parse(load('manifest.json'))
    const meta = {
      channel: manifest.channel,
      version: manifest.version,
      commit: manifest.commit,
      source_ref: manifest.source_ref,
      run_id: String(manifest.run_id),
      run_attempt: String(manifest.run_attempt),
      run_number: String(manifest.run_number),
    }
    assert.equal(manifest.channel, 'release')
    assert.equal(manifest.commit, context.sha)
    assert.equal(manifest.source_ref, context.ref)
    assert.equal(meta.run_id, String(context.runId))
    assert.equal(meta.run_attempt, env.BUILD_ATTEMPT)
    assert.equal(manifest.version, version)
    assert.equal(manifest.arch, arch.key)
    assert.equal(manifest.target, arch.target)
    assert.ok(typeof manifest.toolchain === 'string' && manifest.toolchain.length > 0)
    if (common) assert.deepEqual(meta, common)
    else common = meta
    const expectedZips = kinds.map(
      ({ kind }) => `CasureaTools-${version}-windows-${arch.key}-${kind}.zip`,
    )
    const candidateNames = [...expectedZips, 'SHA256SUMS', 'manifest.json', 'digest.json']
    assert.deepEqual(fs.readdirSync(dir).sort(), [...candidateNames].sort())
    assert.equal(manifest.packages.length, kinds.length)
    assert.deepEqual(manifest.packages.map(pkg => pkg.name).sort(), [...expectedZips].sort())
    const checksums = []
    for (const { kind, crt } of kinds) {
      const name = `CasureaTools-${version}-windows-${arch.key}-${kind}.zip`
      const pkg = manifest.packages.find(entry => entry.name === name)
      assert.ok(pkg, `缺少 ${name} 的清单条目`)
      assert.equal(pkg.kind, kind)
      assert.equal(pkg.arch, arch.key)
      assert.equal(pkg.target, arch.target)
      assert.equal(pkg.crt, crt)
      assert.equal(pkg.checks?.pe_machine_gui, true)
      assert.equal(pkg.checks?.version, true)
      assert.equal(pkg.checks?.crt, true)
      assert.equal(pkg.checks?.extraction, true)
      assert.equal(pkg.checks?.self_check, true)
      assert.equal(pkg.image_capabilities?.passed, true)
      assert.equal(pkg.api_capabilities?.passed, true)
      const data = load(name)
      const hash = sha256(data)
      assert.equal(pkg.size, data.length)
      assert.equal(pkg.sha256, hash)
      files.push({ name, data, hash })
      checksums.push(`${hash}  ${name}`)
      packages.push(pkg)
    }
    assert.deepEqual(
      load('SHA256SUMS').toString().trimEnd().split('\n').sort(),
      checksums.sort(),
    )
    const digest = JSON.parse(load('digest.json'))
    assert.equal(digest.arch, arch.key)
    assert.equal(digest.version, manifest.version)
    const digestNames = [...expectedZips, 'manifest.json', 'SHA256SUMS']
    assert.deepEqual(Object.keys(digest.files).sort(), [...digestNames].sort())
    for (const name of digestNames) {
      assert.equal(digest.files[name], sha256(load(name)))
    }
    architectureEntries.push({
      arch: arch.key,
      target: arch.target,
      toolchain: manifest.toolchain,
    })
  }
  const manifest = {
    channel: common.channel,
    version: common.version,
    commit: common.commit,
    source_ref: common.source_ref,
    run_id: common.run_id,
    run_attempt: common.run_attempt,
    run_number: common.run_number,
    architectures: architectureEntries,
    packages,
    feature_differences: [],
    desktop_test: 'not_run',
  }
  const manifestData = Buffer.from(JSON.stringify(manifest, null, 2))
  const sums = Buffer.from(
    packages.map(pkg => `${pkg.sha256}  ${pkg.name}\n`).join(''),
  )
  files.push({ name: 'manifest.json', data: manifestData, hash: sha256(manifestData) })
  files.push({ name: 'SHA256SUMS', data: sums, hash: sha256(sums) })
  assert.equal(new Set(files.map(file => file.name)).size, files.length)
  assert.equal(files.length, architectures.length * kinds.length + 2)
  return { files, version }
}

function releaseNotes(ctx, env, version, previous, git) {
  const run = `${env.GITHUB_SERVER_URL}/${env.GITHUB_REPOSITORY}/actions/runs/${ctx.runId}`
  const range = previous ? `${previous}..${ctx.sha}` : ctx.sha
  const log = git('log', '--format=* %s (%h)', range, '--')
  const changes = log.length > 30000 ? `${log.slice(0, 30000)}\n…` : log
  return [
    `**来源** \`${ctx.ref}\``, `**版本** \`${version}\``, `**提交** \`${ctx.sha}\``,
    `[构建 ${ctx.runNumber}](${run}) · ${env.BUILT_AT}`,
    '### 提交记录', changes || '没有新增提交',
  ].join('\n\n')
}

async function publish(github, ctx, env, git = (...args) => execFileSync('git', args, { encoding: 'utf8' }).trim()) {
  const { files, version } = verifyCandidate(ctx, env)
  const repo = ctx.repo
  const api = github.rest.repos
  const tag = ctx.ref.slice('refs/tags/'.length)
  const name = `Casurea Tools ${version}`
  const releases = await github.paginate(api.listReleases, { ...repo, per_page: 100 })
  let target = releases.find(r => r.tag_name === tag)
  const marker = `<!-- candidate ${ctx.sha} -->`
  const stable = releases.filter(r => !r.prerelease && /^[vV]?\d+\.\d+\.\d+\.\d+$/.test(r.tag_name))
  assert.equal((await api.getCommit({ ...repo, ref: ctx.ref })).data.sha, ctx.sha, '正式标签已移动')
  assert.ok(!stable.some(r => r.tag_name !== tag && versionOf(r.tag_name) === version), '同一版本已有其他标签')
  if (target) {
    assert.ok(!target.prerelease && target.body?.includes(marker), '同名正式版本属于其他提交或来源不明')
    if (!target.draft) return console.log('正式版本已完整发布，保留原附件')
  }
  const prior = stable.filter(r => !r.draft && r.tag_name !== tag)
    .sort((a, b) => b.published_at.localeCompare(a.published_at))[0]
  const previous = prior && `refs/tags/${prior.tag_name}`
  const notes = releaseNotes(ctx, env, version, previous, git)
  const pending = `**更新中，附件尚不完整**\n\n${marker}\n${notes}`
  const params = { ...repo, tag_name: tag, target_commitish: ctx.sha, name, prerelease: false, body: pending }
  if (target) {
    await api.updateRelease({ ...repo, release_id: target.id, body: pending })
  } else {
    target = (await api.createRelease({ ...params, draft: true })).data
  }

  const release = { ...repo, release_id: target.id }
  const listAssets = () => github.paginate(api.listReleaseAssets, { ...release, per_page: 100 })
  const obsolete = new Set([`CasureaTools-${version}-windows-x64-static-single.zip`])
  try {
    const old = await listAssets()
    for (const asset of old) {
      if (files.some(f => f.name === asset.name) || obsolete.has(asset.name)) {
        await api.deleteReleaseAsset({ ...repo, asset_id: asset.id })
      }
    }
    for (const { name, data } of files) {
      await api.uploadReleaseAsset({ ...release, name, data })
    }
    const uploaded = await listAssets()
    assert.deepEqual(uploaded.map(asset => asset.name).sort(), files.map(file => file.name).sort())
    for (const file of files) {
      const asset = uploaded.find(item => item.name === file.name)
      assert.equal(asset?.state, 'uploaded')
      assert.equal(asset.size, file.data.length)
      assert.equal(asset.digest, `sha256:${file.hash}`)
    }
    assert.equal((await api.getCommit({ ...repo, ref: ctx.ref })).data.sha, ctx.sha, '正式标签已移动')
    await api.updateRelease({ ...release, name, body: `${marker}\n${notes}`, draft: false, prerelease: false })
  } catch (error) {
    // 最后一次请求可能已在服务器生效，连接中断时先核实正式版是否已发布
    if ((await api.getRelease(release)).data.draft) {
      await api.updateRelease({ ...release, body: pending.replace('更新中', '更新失败') })
    }
    throw error
  }
}

module.exports = { publish, verifyCandidate }
