#!/usr/bin/env node
'use strict';

const fs = require('node:fs');
const path = require('node:path');

function arg(name, fallback) {
  const index = process.argv.indexOf(`--${name}`);
  return index === -1 ? fallback : process.argv[index + 1];
}

const version = arg('version');
const tag = arg('tag', `v${version}`);
const repo = arg('repo');
const sigs = arg('sigs', 'sigs');

if (!version || !repo) {
  console.error('usage: latest-json.cjs --version 1.0.9 --repo owner/name [--tag v1.0.9] [--sigs dir]');
  process.exit(2);
}

if (!fs.existsSync(sigs)) {
  console.error(`signature folder not found: ${sigs}`);
  process.exit(1);
}

const files = fs.readdirSync(sigs);
const windowsSetup = files.filter((file) => /setup\.exe\.sig$/.test(file));
if (windowsSetup.length !== 1) {
  console.error(`expected exactly one setup.exe.sig in ${sigs}, found ${windowsSetup.length}`);
  process.exit(1);
}

const signature = fs.readFileSync(path.join(sigs, windowsSetup[0]), 'utf8').trim();
const asset = windowsSetup[0].replace(/\.sig$/, '');
const manifest = {
  version,
  notes: `MoliCompressor ${version}`,
  pub_date: new Date().toISOString().replace(/\.\d{3}Z$/, 'Z'),
  platforms: {
    'windows-x86_64': {
      signature,
      url: `https://github.com/${repo}/releases/download/${tag}/${asset}`,
    },
  },
};

process.stdout.write(`${JSON.stringify(manifest, null, 2)}\n`);
