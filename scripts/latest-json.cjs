#!/usr/bin/env node
/* Costruisce latest.json per l'updater Tauri a partire dalle firme dei bundle.
   Un solo job lo scrive, così Windows e Linux convivono sempre nello stesso
   manifest (più job che lo scrivono si sovrascriverebbero a vicenda).

   La firma Windows è obbligatoria: senza, gli utenti non hanno nulla da
   scaricare. L'AppImage è opzionale, così un bundle Linux che non compila non
   blocca gli aggiornamenti già pronti per Windows. */
'use strict';

const fs = require('fs');
const path = require('path');

function arg(name, fallback) {
  const index = process.argv.indexOf(`--${name}`);
  if (index === -1) return fallback;
  return process.argv[index + 1];
}

const version = arg('version');
const tag = arg('tag', `v${version}`);
const repo = arg('repo');
const sigs = arg('sigs', 'sigs');
const notes = arg('notes', `MoliCompressor ${version}`);

if (!version || !repo) {
  console.error('usage: latest-json.cjs --version 1.0.3 --repo owner/name [--tag v1.0.3] [--sigs dir]');
  process.exit(2);
}

if (!fs.existsSync(sigs)) {
  console.error(`signature folder not found: ${sigs}`);
  process.exit(1);
}

const files = fs.readdirSync(sigs);
const pick = (pattern, required) => {
  const match = files.filter((file) => pattern.test(file));
  if (match.length === 0) {
    if (required) {
      console.error(`missing signature matching ${pattern} in ${sigs}`);
      process.exit(1);
    }
    return null;
  }
  if (match.length > 1) {
    console.error(`expected at most one ${pattern} in ${sigs}, found ${match.length}`);
    process.exit(1);
  }
  return match[0];
};

const windowsSetup = pick(/setup\.exe\.sig$/, true);
const linuxAppImage = pick(/\.AppImage\.sig$/, false);
if (!linuxAppImage) {
  console.error('no AppImage signature: publishing the Windows entry only');
}

const read = (file) => fs.readFileSync(path.join(sigs, file), 'utf8').trim();
const url = (asset) => `https://github.com/${repo}/releases/download/${tag}/${asset}`;
const entry = (file) => ({
  signature: read(file),
  url: url(file.replace(/\.sig$/, '')),
});

const platforms = { 'windows-x86_64': entry(windowsSetup) };
if (linuxAppImage) platforms['linux-x86_64'] = entry(linuxAppImage);

const manifest = {
  version,
  notes,
  pub_date: new Date().toISOString().replace(/\.\d{3}Z$/, 'Z'),
  platforms,
};

process.stdout.write(`${JSON.stringify(manifest, null, 2)}\n`);
