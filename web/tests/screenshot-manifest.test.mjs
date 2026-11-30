import {execFile} from 'node:child_process';
import {cp, mkdir, mkdtemp, readFile, rm, symlink, writeFile} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {promisify} from 'node:util';
import test from 'node:test';
import assert from 'node:assert/strict';
import sharp from 'sharp';

const run = promisify(execFile);
const webRoot = new URL('..', import.meta.url).pathname;
const themes = ['light', 'dark', 'halloween', 'christmas', 'pride', 'april-fools'];

// A checkout with the sync script and no generated manifest, images, or screenshots.
async function checkout() {
  const root = await mkdtemp(path.join(tmpdir(), 'ephervex-screenshots-'));
  const site = path.join(root, 'web');
  await mkdir(path.join(site, 'scripts'), {recursive: true});
  await cp(path.join(webRoot, 'scripts/screenshots.mjs'), path.join(site, 'scripts/screenshots.mjs'));
  await symlink(path.join(webRoot, 'node_modules'), path.join(site, 'node_modules'));
  return {root, site, manifest: path.join(site, 'src/components/screenshot-manifest.json')};
}

async function screenshots(command, site, ...args) {
  try {
    const {stdout} = await run('node', [path.join(site, 'scripts/screenshots.mjs'), command, ...args]);
    return {code: 0, output: stdout};
  } catch (error) {
    return {code: error.code, output: `${error.stdout}${error.stderr}`};
  }
}

async function writeCaptures(root, state) {
  const directory = path.join(root, 'tools/auto-screenshot-tool/screenshots', state);
  await mkdir(directory, {recursive: true});
  const png = await sharp({create: {width: 1920, height: 1080, channels: 3, background: '#808080'}}).png().toBuffer();
  for (const theme of themes) await writeFile(path.join(directory, `${theme}-1920x1080.png`), png);
}

test('a check without a manifest tells the user to synchronize screenshots', async () => {
  const {root, site} = await checkout();
  try {
    const result = await screenshots('check', site);
    assert.notEqual(result.code, 0);
    assert.match(result.output, /Run npm run screenshots:sync/);
  } finally {
    await rm(root, {recursive: true});
  }
});

test('preparing writes an empty manifest that a check still rejects and never replaces an existing one', async () => {
  const {root, site, manifest} = await checkout();
  try {
    assert.equal((await screenshots('prepare', site)).code, 0);
    assert.deepEqual(JSON.parse(await readFile(manifest, 'utf8')).captures, {});
    const result = await screenshots('check', site);
    assert.notEqual(result.code, 0);
    assert.match(result.output, /Run npm run screenshots:sync/);

    const existing = '{"version":1,"encoder":"kept","captures":{"state":{}}}\n';
    await writeFile(manifest, existing);
    assert.equal((await screenshots('prepare', site)).code, 0);
    assert.equal(await readFile(manifest, 'utf8'), existing);
  } finally {
    await rm(root, {recursive: true});
  }
});

test('a first sync starts without a previous manifest and produces assets that pass the check', async () => {
  const {root, site, manifest} = await checkout();
  try {
    await writeCaptures(root, 'instances-overview');
    const synced = await screenshots('sync', site);
    assert.equal(synced.code, 0, synced.output);
    assert.deepEqual(Object.keys(JSON.parse(await readFile(manifest, 'utf8')).captures), ['instances-overview']);
    const checked = await screenshots('check', site);
    assert.equal(checked.code, 0, checked.output);
  } finally {
    await rm(root, {recursive: true});
  }
});
