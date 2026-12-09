// Builds the Rust recovery engine for every CPU type of this OS and copies the
// binaries to engine/dist/<os>-<arch>/, where electron-builder picks them up
// (see extraResources in electron-builder.yml).
//
//   node scripts/build-engine.mjs          all architectures for this OS
//   node scripts/build-engine.mjs arm64    only one
//
// Windows builds must run on Windows (they need the MSVC linker); macOS builds on a Mac.

/* eslint-disable @typescript-eslint/explicit-function-return-type -- plain Node script */

import { execFileSync } from 'node:child_process'
import { copyFileSync, mkdirSync } from 'node:fs'
import { join } from 'node:path'

const TARGETS = {
  darwin: [
    ['aarch64-apple-darwin', 'mac-arm64'],
    ['x86_64-apple-darwin', 'mac-x64']
  ],
  win32: [
    ['x86_64-pc-windows-msvc', 'win-x64'],
    ['aarch64-pc-windows-msvc', 'win-arm64']
  ],
  linux: [['x86_64-unknown-linux-gnu', 'linux-x64']]
}

const only = process.argv[2]
const targets = (TARGETS[process.platform] ?? []).filter(([, dir]) => !only || dir.endsWith(only))
if (targets.length === 0) {
  console.error(`No engine targets for ${process.platform}${only ? ` / ${only}` : ''}`)
  process.exit(1)
}

const exe = process.platform === 'win32' ? 'quiterecover-engine.exe' : 'quiterecover-engine'
const run = (cmd, args) =>
  execFileSync(cmd, args, { stdio: 'inherit', shell: process.platform === 'win32' })

for (const [triple, dir] of targets) {
  console.log(`\n▶ Building recovery engine for ${dir} (${triple})`)
  run('rustup', ['target', 'add', triple])
  run('cargo', ['build', '--release', '--manifest-path', 'engine/Cargo.toml', '--target', triple])
  const out = join('engine', 'dist', dir)
  mkdirSync(out, { recursive: true })
  copyFileSync(join('engine', 'target', triple, 'release', exe), join(out, exe))
  console.log(`✔ ${join(out, exe)}`)
}
