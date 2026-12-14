const vscode = require('vscode');
const fs = require('node:fs');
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
  register('connect', async () => {
    const code = await vscode.window.showInputBox({prompt:'Paste the code copied by Activity → IDEs → Enable IDE refresh', password:true});
    if (!code) return;
    if (!/^\d{1,5}-[a-f0-9]{32}$/.test(code.trim())) throw Error('Invalid window code');
    generation++; target = code.trim(); automatic = false;
    vscode.window.showInformationMessage('CodeThread window selected. Send a buffer, selection or project.');
  });
  register('disconnect', async () => { generation++; target = undefined; automatic = false; });
  register('auto', async () => {
    if (!target) throw Error('Connect to a CodeThread window first.');
    automatic = !automatic;
    vscode.window.showInformationMessage('CodeThread refresh on save ' + (automatic ? 'enabled for the active editor' : 'disabled'));
  });
  async function open(args, source, requested = generation) {
    if (requested !== generation) return;
    const destination = target;
    const saved = context.globalState.get('exe');
    const exe = saved && fs.existsSync(saved) ? saved : await pick();
    if (!exe) return;
    if (requested !== generation) return;
    if (destination) args = ['--refresh',destination,...args];
    const child = spawn(exe, args, { cwd: path.dirname(exe), shell: false,
      windowsHide: false, stdio: [source === undefined ? 'ignore' : 'pipe', 'ignore', 'ignore'] });
    child.on('error', error);
    if (destination) child.on('exit', code => {
      if (code && requested === generation && target === destination) {
        automatic = false;
        error(Error('Refresh failed. Check the buffer size and reconnect if the window closed.'));
      }
    });
    if (source !== undefined) {
      child.stdin.on('error', error);
      child.stdin.end(source, 'utf8');
    }
    child.unref();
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
      await open(['--editor-stdin', bufferName(doc)], text);
    });
  }
  if (vscode.workspace.onDidSaveTextDocument) context.subscriptions.push(
    vscode.workspace.onDidSaveTextDocument(doc => {
      if (automatic && target && doc === vscode.window.activeTextEditor?.document && doc.getText().trim())
        open(['--editor-stdin', bufferName(doc)], doc.getText()).catch(error);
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
    await open(['--open', uri.fsPath], undefined, requested);
  });
}
module.exports = { activate };
