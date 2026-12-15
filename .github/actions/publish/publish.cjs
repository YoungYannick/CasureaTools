const assert = require('node:assert/strict')
const { createHash } = require('node:crypto')
const { execFileSync } = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')

const kinds = ['static-portable', 'dynamic-portable']
const sha256 = data => createHash('sha256').update(data).digest('hex')
const versionOf = tag => tag.replace(/^[vV]/, '')

// 正式日期、各段范围由 Rust 打包入口统一校验，发布前再逐项核对同一份清单
function verifyCandidate(context, env) {
  const dir = path.join(env.RUNNER_TEMP, 'candidate')
  const load = name => fs.readFileSync(path.join(dir, name))
  const manifest = JSON.parse(load('manifest.json'))
  assert.equal(context.eventName, 'push')
  assert.match(context.ref, /^refs\/tags\/[vV]?\d+\.\d+\.\d+\.\d+$/)
  assert.equal(manifest.channel, 'release')
  assert.equal(manifest.commit, context.sha)
  assert.equal(manifest.source_ref, context.ref)
  assert.equal(String(manifest.run_id), String(context.runId))
  assert.equal(String(manifest.run_attempt), env.BUILD_ATTEMPT)
  assert.equal(manifest.version, versionOf(context.ref.slice('refs/tags/'.length)))
  const zips = kinds.map(kind => `CasureaTools-${manifest.version}-windows-x64-${kind}.zip`)
  const names = [...zips, 'SHA256SUMS', 'manifest.json']
  assert.deepEqual(fs.readdirSync(dir).sort(), [...names].sort())
  assert.deepEqual(manifest.packages.map(pkg => pkg.name).sort(), zips.sort())
  const files = names.map(name => {
    const data = load(name)
    return { name, data, hash: sha256(data) }
  })
  const checksums = manifest.packages.map(pkg => {
    const file = files.find(entry => entry.name === pkg.name)
    assert.equal(pkg.size, file.data.length)
    assert.equal(pkg.sha256, file.hash)
    return `${file.hash}  ${pkg.name}`
  })
  assert.deepEqual(load('SHA256SUMS').toString().trimEnd().split('\n').sort(), checksums.sort())
  return { files, version: manifest.version }
}

function releaseNotes(ctx, env, version, previous, git) {
  const run = `${env.GITHUB_SERVER_URL}/${env.GITHUB_REPOSITORY}/actions/runs/${ctx.runId}`
  const range = previous ? `${previous}..${ctx.sha}` : ctx.sha
  const log = git('log', '--format=* %s (%h)', range, '--')
  const changes = log.length > 30000 ? `${log.slice(0, 30000)}\n…` : log
  return [
    `**来源** \`${ctx.ref}\``, `**版本** \`${version}\``, `**提交** \`${ctx.sha}\``,
    `[构建 ${ctx.runNumber}](${run}) · ${env.BUILT_AT}`,
    '提供硬件摘要、工具搜索、格式转换、编解码、生成和文本对比，支持中英文界面',
    'Windows x64 提供静态和动态便携版。动态便携版随包提供 VC 运行库 DLL，依赖系统 UCRT',
    'CI 已通过格式检查、Clippy、自动测试和两个便携包的解压启动自检，桌面实测另行记录',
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
  try {
    const old = await listAssets()
    for (const asset of old) {
      if (files.some(f => f.name === asset.name) || asset.name === `CasureaTools-${version}-windows-x64-static-single.zip`) {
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
