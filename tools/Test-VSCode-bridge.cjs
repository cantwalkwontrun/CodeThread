// Run with node tools/Test-VSCode-bridge.cjs. No editor, process or network is started.
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const path = require('node:path');
const { EventEmitter } = require('node:events');
const vm = require('node:vm');
const { test } = require('node:test');

function fixture(onError = assert.fail) {
  const commands = {};
  const sent = [];
  let choose, folder, onSave, saved;
  const document = { languageId: 'rust', getText: () => 'fn demo() {}' };
  const vscode = {
    commands: { registerCommand: (id, run) => { commands[id] = run; } },
    window: {
      activeTextEditor: { document, selection: { start: { line: 2 } } },
      showInputBox: async () => '10000-' + '0'.repeat(32),
      showOpenDialog: () => new Promise(resolve => { choose = resolve; }),
      showWorkspaceFolderPick: () => new Promise(resolve => { folder = resolve; }),
      showInformationMessage() {},
      showErrorMessage: onError,
    },
    workspace: { onDidSaveTextDocument: f => { onSave = f; } },
  };
  const proc = {
    spawn(exe, args, options) {
      const record = { args, options };
      const child = Object.assign(new EventEmitter(), {
        unref() {},
        stdin: Object.assign(new EventEmitter(), { end(source) { record.source = source; } }),
      });
      record.child = child;
      sent.push(record);
      return child;
    },
  };
  const mod = { exports: {} };
  const source = readFileSync(path.join(__dirname, '../ide/vscode/extension.js'), 'utf8');
  vm.runInNewContext(source, {
    module: mod,
    require: id => ({
      vscode, 'node:crypto': require('node:crypto'), 'node:path': path, 'node:fs': { existsSync: () => true }, 'node:child_process': proc,
    })[id],
  });
  mod.exports.activate({
    subscriptions: [],
    globalState: { get: () => saved, update: async (_, value) => { saved = value; } },
  });
  return {
    document,
    switchFile: () => { vscode.window.activeTextEditor.document = { ...document }; },
    run: name => commands['codethread.' + name](),
    choose: () => choose([{ fsPath: path.resolve('CodeThread.exe') }]),
    folder: () => folder({ uri: { scheme: 'file', fsPath: path.resolve('.') } }),
    save: (text = 'fn demo() {}') => {
      document.getText = () => text;
      onSave(document);
    }, sent,
  };
}

test('disconnect while choosing the executable drops the pending source', async () => {
  const f = fixture();
  await f.run('connect');
  const pending = f.run('buffer');
  await f.run('disconnect');
  f.choose();
  await pending;
  assert.equal(f.sent.length, 0);
});

test('reconnecting during a workspace picker invalidates the original selection', async () => {
  const f = fixture();
  await f.run('connect');
  const pending = f.run('project');
  await f.run('connect');
  f.folder();
  await pending;
  assert.equal(f.sent.length, 0);
});

test('a late failure cannot stop automatic updates on a new connection', async () => {
  const f = fixture();
  await f.run('connect');
  const pending = f.run('buffer');
  f.choose();
  await pending;
  assert.equal(f.sent[0].args[0], '--refresh');
  await f.run('connect');
  await f.run('auto');
  f.sent[0].child.emit('exit', 1);
  f.save();
  assert.equal(f.sent.length, 2);
  assert.match(f.sent[1].args[3], /^ct-doc-[a-f0-9]{32}\/buffer\.rs$/);
  assert.notEqual(f.sent[1].args[3], f.sent[0].args[3]);
});

test('rapid saves send the latest snapshot after a slow helper finishes', async () => {
  const f = fixture();
  await f.run('connect');
  await f.run('auto');
  const pending = f.run('choose');
  f.choose();
  await pending;
  f.save('first');
  f.save('second');
  f.save('third');
  assert.equal(f.sent.length, 1);
  f.sent[0].child.emit('exit', 1);
  assert.equal(f.sent.length, 2);
  assert.equal(f.sent[1].source, 'third');
  assert.equal(f.sent[1].args[3], f.sent[0].args[3]);
  f.sent[1].child.emit('exit', 0);
  f.save('fourth');
  assert.equal(f.sent[2].source, 'fourth');
  f.save('fifth');
  await f.run('disconnect');
  f.sent[2].child.emit('exit', 0);
  assert.equal(f.sent.length, 3);
});

test('a save during executable selection follows a manual selection even if it fails', async () => {
  const errors = [];
  const f = fixture(message => errors.push(message));
  await f.run('connect');
  await f.run('auto');
  const pending = f.run('selection');
  f.save('latest');
  f.choose();
  await pending;
  assert.equal(f.sent.length, 1);
  assert.match(f.sent[0].args[3], /\/selection-line-3\.rs$/);
  f.sent[0].child.emit('exit', 1);
  assert.equal(errors.length, 1);
  assert.match(errors[0], /Refresh failed/);
  assert.equal(f.sent[1].source, 'latest');
  f.sent[1].child.emit('exit', 0);
  f.save('next');
  assert.equal(f.sent[2].source, 'next');
});

test('a save with the same filename as a pending selection still follows it', async () => {
  const f = fixture();
  Object.assign(f.document, { languageId: 'ruby', fileName: 'selection-line-3.rb', getText: () => 'selected' });
  await f.run('connect');
  await f.run('auto');
  const pending = f.run('selection');
  f.save('whole file');
  f.choose();
  await pending;
  assert.equal(f.sent.length, 1);
  assert.equal(f.sent[0].source, 'selected');
  f.sent[0].child.emit('exit', 0);
  assert.equal(f.sent[1].source, 'whole file');
  assert.equal(f.sent[0].args[3], f.sent[1].args[3]);
  f.sent[1].child.emit('exit', 0);
});

test('saves during executable selection retain only the newest snapshot', async () => {
  const f = fixture();
  await f.run('connect');
  await f.run('auto');
  const pending = f.run('buffer');
  f.save('latest');
  f.choose();
  await pending;
  assert.equal(f.sent.length, 1);
  assert.equal(f.sent[0].source, 'latest');
});

test('automatic disable drops pending saves but preserves direct requests', async () => {
  const f = fixture();
  await f.run('connect');
  await f.run('auto');
  const pending = f.run('buffer');
  f.choose();
  await pending;
  f.save('obsolete');
  await f.run('auto');
  f.sent[0].child.emit('exit', 0);
  assert.equal(f.sent.length, 1);
  await f.run('auto');
  f.save('busy');
  await f.run('buffer');
  f.save('obsolete again');
  await f.run('auto');
  f.sent[1].child.emit('exit', 0);
  assert.equal(f.sent[2].source, 'busy');
  f.sent[2].child.emit('exit', 0);
  f.switchFile();
  await f.run('buffer');
  assert.notEqual(f.sent[2].args[3], f.sent[3].args[3]);
});

test('disabling during picker invalidates a pending automatic save', async () => {
  const f = fixture();
  await f.run('connect');
  await f.run('auto');
  f.save();
  await f.run('auto');
  await f.run('auto');
  f.choose();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(f.sent.length, 0);
});

test('only standalone editor windows detach from the extension host', async () => {
  const f = fixture();
  const pending = f.run('selection');
  f.choose();
  await pending;
  assert.equal(f.sent[0].options.detached, true);
  await f.run('connect');
  await f.run('buffer');
  assert.equal(f.sent[1].options.detached, false);
});
