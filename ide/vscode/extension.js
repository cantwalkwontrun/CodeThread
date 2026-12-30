const vscode = require('vscode');
const fs = require('node:fs');
const { randomBytes } = require('node:crypto');
const path = require('node:path');
const { spawn } = require('node:child_process');

function activate(context) {
  const pick = async () => {
    const selected = await vscode.window.showOpenDialog({
      title: 'Choose the CodeThread desktop executable',
      filters: { 'Windows application': ['exe'] },
      canSelectMany: false, canSelectFolders: false, canSelectFiles: true
    });
    if (!selected?.length) return;
    const file = selected[0].fsPath;
    if (path.basename(file).toLowerCase() !== 'codethread.exe') {
      throw new Error('Select CodeThread.exe from your CodeThread package.');
    }
    await context.globalState.update('exe', file);
    return file;
  };
  const error = (e) => vscode.window.showErrorMessage('CodeThread — ' + e.message);
  const register = (key, f) => context.subscriptions.push(
    vscode.commands.registerCommand('codethread.' + key, () => f().catch(error))
  );
  let target, automatic = false, generation = 0;
  let busy = false, queued, autoVersion = 0;
  let documents = new WeakMap();
  function snapshotName(doc, name) {
    if (!target) return name;
    if (!documents.has(doc)) documents.set(doc, randomBytes(16).toString('hex'));
    return 'ct-doc-' + documents.get(doc) + '/' + name;
  }
  register('connect', async () => {
    const code = await vscode.window.showInputBox({prompt:'Paste the code copied by Activity → Connect an editor → Enable IDE refresh', password:true});
    if (!code) return;
    if (!/^\d{1,5}-[a-f0-9]{32}$/.test(code.trim())) throw Error('Invalid window code');
    documents = new WeakMap();
    generation++; busy = false; queued = undefined; target = code.trim(); automatic = false;
    vscode.window.showInformationMessage('CodeThread window selected. Send a buffer, selection or project.');
  });
  register('disconnect', async () => { generation++; busy = false; queued = undefined; target = undefined; automatic = false; });
  register('auto', async () => {
    if (!target) throw Error('Connect to a CodeThread window first.');
    automatic = !automatic;
    autoVersion++;
    if (!automatic && queued?.auto !== undefined) queued = undefined;
    vscode.window.showInformationMessage('CodeThread refresh on save ' + (automatic ? 'enabled for the active editor' : 'disabled'));
  });
  async function open(kind, args, source, requested = generation, auto) {
    if (requested !== generation) return;
    const destination = target;
    // One helper at a time per connection. Manual requests take priority.
    if (destination && busy) {
      if (!queued || queued.auto !== undefined || auto === undefined) queued = { kind, args, source, auto };
      return;
    }
    busy = !!destination;
    let launched = false, finished = false;
    const complete = failure => {
      if (finished || requested !== generation) return;
      finished = true;
      busy = false;
      const next = queued;
      queued = undefined;
      if (failure && (!next || auto === undefined)) {
        if (!next) automatic = false;
        error(failure);
      }
      if (next) open(next.kind, next.args, next.source, requested, next.auto).catch(error);
    };
    try {
      const saved = context.globalState.get('exe');
      const exe = saved && fs.existsSync(saved) ? saved : await pick();
      if (requested !== generation || (auto !== undefined && (!automatic || auto !== autoVersion))) return;
      if (!exe) { queued = undefined; return; }
      // A save can supersede the same buffer, never a selection or project.
      if (destination && queued && (queued.auto === undefined || auto !== undefined ||
          (kind === 'buffer' && args[1] === queued.args[1]))) return;
      if (destination) args = ['--refresh', destination, ...args];
      const child = spawn(exe, args, { cwd: path.dirname(exe), shell: false,
        // Standalone previews must survive the extension host exiting.
        detached: !destination, windowsHide: false, stdio: [source === undefined ? 'ignore' : 'pipe', 'ignore', 'ignore'] });
      child.once('error', destination ? complete : error);
      if (destination) {
        launched = true;
        child.once('exit', code => complete(code === 0 ? undefined :
          Error('Refresh failed. Check the buffer size and reconnect if the window closed.')));
      }
      if (source !== undefined) {
        child.stdin.on('error', e => {
          if (requested === generation && !queued && !finished) error(e);
        });
        child.stdin.end(source, 'utf8');
      }
      child.unref();
    } finally {
      if (destination && !launched) complete();
    }
  }
  function bufferName(doc) {
    const ext = { rust: 'rs', javascript: 'js', javascriptreact: 'jsx',
      typescript: 'ts', typescriptreact: 'tsx', python: 'py', csharp: 'cs',
      lua: 'lua', java: 'java', go: 'go', c: 'c', cpp: 'cpp' }[doc.languageId];
    return ext ? 'buffer.' + ext : path.basename(doc.fileName);
  }
  register('choose', pick);
  for (const id of ['buffer', 'selection']) {
    register(id, async () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor) throw new Error('Open a source file first.');
      const doc = editor.document;
      const text = doc.getText(id === 'selection' ? editor.selection : undefined);
      if (!text.trim()) throw new Error('Select some text first.');
      const name = bufferName(doc);
      const source = id === 'selection'
        ? 'selection-line-' + (editor.selection.start.line + 1) + path.extname(name)
        : name;
      await open(id, ['--editor-stdin', snapshotName(doc, source)], text);
    });
  }
  if (vscode.workspace.onDidSaveTextDocument) context.subscriptions.push(
    vscode.workspace.onDidSaveTextDocument(doc => {
      if (!automatic || !target || doc !== vscode.window.activeTextEditor?.document) return;
      const source = doc.getText();
      if (source.trim()) open('buffer', ['--editor-stdin', snapshotName(doc, bufferName(doc))], source, generation, autoVersion).catch(error);
    })
  );
  register('project', async () => {
    const requested = generation;
    let uri = vscode.workspace.workspaceFile;
    if (!uri || uri.scheme !== 'file') {
      const folders = vscode.workspace.workspaceFolders || [];
      uri = folders.length === 1 ? folders[0].uri : (await vscode.window.showWorkspaceFolderPick())?.uri;
    }
    if (!uri || uri.scheme !== 'file') throw new Error('Open a local folder or saved workspace.');
    await open('project', ['--open', uri.fsPath], undefined, requested);
  });
}
module.exports = { activate };
