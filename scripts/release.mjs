#!/usr/bin/env node
// Publishes a new version: bumps the version everywhere, commits, tags and pushes.
// GitHub Actions then builds every installer and attaches them to a Release.
//
//   npm run release -- 0.2.0
import { execSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'

const version = process.argv[2]
if (!/^\d+\.\d+\.\d+$/.test(version ?? '')) {
  console.error('Usage: npm run release -- <version>   (for example 0.2.0)')
  process.exit(1)
}
const sh = (cmd) => execSync(cmd, { stdio: 'inherit' })
if (execSync('git status --porcelain').toString().trim()) {
  console.error('Commit or discard your changes first.')
  process.exit(1)
}

const pkg = JSON.parse(readFileSync('package.json', 'utf8'))
pkg.version = version
writeFileSync('package.json', JSON.stringify(pkg, null, 2) + '\n')

const cargo = readFileSync('Cargo.toml', 'utf8').replace(
  /(\[workspace\.package\][^[]*?\nversion = ")[^"]+(")/,
  `$1${version}$2`,
)
writeFileSync('Cargo.toml', cargo)

sh('npm install --package-lock-only --no-audit --no-fund')
sh('cargo metadata --format-version 1 > /dev/null')
sh(`git commit -am "Release v${version}"`)
sh(`git tag v${version}`)
sh('git push')
sh(`git push origin v${version}`)
console.log(`\nv${version} pushed. Builds: https://github.com/<you>/<repo>/actions`)
