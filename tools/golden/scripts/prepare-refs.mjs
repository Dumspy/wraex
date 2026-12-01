// Fetches the references into the git-ignored ref/ (tools/refs.py, at the revs
// pinned in refs.json), then installs their dependencies and builds their data
// indexes, which are generated, not committed. Uses `npm ci` (never `npm
// install`, which would rewrite the lockfile). Everything written is gitignored;
// a stamp per reference makes a repeat run a no-op unless the rev moved (pass
// --force to prepare again anyway).
import { execSync } from 'node:child_process'
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import path from 'node:path'

const repoRoot = path.resolve(import.meta.dirname, '../../..')
const ref = (name) => path.resolve(repoRoot, 'ref', name)
const run = (cmd, cwd) => {
  console.log(`$ (${path.relative(process.cwd(), cwd) || '.'}) ${cmd}`)
  execSync(cmd, { cwd, stdio: 'inherit' })
}

const force = process.argv.includes('--force')

run('python3 tools/refs.py fetch', repoRoot)

for (const name of ['apt', 'ee2']) {
  const renderer = path.join(ref(name), 'renderer')
  // node_modules is gitignored by the reference itself, so the stamp does not
  // dirty the checkout.
  const stamp = path.join(renderer, 'node_modules', '.wraex-prepared')
  // fetch just put ref/<name> at the rev in refs.json, so this is that rev.
  const rev = execSync('git rev-parse HEAD', { cwd: ref(name), encoding: 'utf8' }).trim()
  if (!force && existsSync(stamp) && readFileSync(stamp, 'utf8').trim() === rev) {
    console.log(`${name}: already prepared at ${rev.slice(0, 12)} (--force to redo)`)
    continue
  }
  run('npm ci --no-audit --no-fund', renderer)
  if (name === 'apt') {
    // PoE1 has no npm script; the module runs itself when executed directly.
    run('node src/assets/make-index-files.mjs', renderer)
  } else {
    run('npm run make-index-files', renderer)
  }
  mkdirSync(path.dirname(stamp), { recursive: true })
  writeFileSync(stamp, `${rev}\n`)
}
