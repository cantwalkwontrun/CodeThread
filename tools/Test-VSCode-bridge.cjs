// Run with node tools/Test-VSCode-bridge.cjs. No editor, process or network is started.
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const path = require('node:path');
const { EventEmitter } = require('node:events');
const vm = require('node:vm');
const { test } = require('node:test');

function fixture() {
  const commands = {};
  const sent = [];
  let choose, folder, onSave, saved;
  const document = { languageId: 'rust', getText: () => 'fn demo() {}' };
  const vscode = {
    commands: { registerCommand: (id, run) => { commands[id] = run; } },
    window: {
      activeTextEditor: { document },
      showInputBox: async () => '10000-' + '0'.repeat(32),
      showOpenDialog: () => new Promise(resolve => { choose = resolve; }),
      showWorkspaceFolderPick: () => new Promise(resolve => { folder = resolve; }),
      showInformationMessage() {},
      showErrorMessage(message) { assert.fail(message); },
    },
    workspace: { onDidSaveTextDocument: f => { onSave = f; } },
  };
  const proc = {
    spawn(exe, args) {
      const record = { args };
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
      vscode, 'node:path': path, 'node:fs': { existsSync: () => true }, 'node:child_process': proc,
    })[id],
  });
  mod.exports.activate({
    subscriptions: [],
    globalState: { get: () => saved, update: async (_, value) => { saved = value; } },
  });
  return {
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
  assert.equal(f.sent[1].args[3], 'buffer.rs');
});

test('rapid saves send the latest snapshot after a slow helper finishes', async () => {
  const f = fixture();
  await f.run('connect');
  await f.run('auto');
  const pending = f.run('buffer');
  f.choose();
  await pending;
  f.save('second');
  f.save('third');
  assert.equal(f.sent.length, 1);
  f.sent[0].child.emit('exit', 1);
  assert.equal(f.sent.length, 2);
  assert.equal(f.sent[1].source, 'third');
  f.sent[1].child.emit('exit', 0);
  f.save('fourth');
  assert.equal(f.sent[2].source, 'fourth');
  f.save('fifth');
  await f.run('disconnect');
  f.sent[2].child.emit('exit', 0);
  assert.equal(f.sent.length, 3);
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
