// Run as a VS Code extension-host test in an isolated user profile.
// Select the build under test when prompted. Check the resulting CodeThread
// import separately: command completion alone does not prove delivery.
const vscode = require('vscode');
const assert = require('node:assert/strict');

exports.run = async () => {
  const extension = vscode.extensions.getExtension('codethread-local.codethread-local');
  assert.ok(extension && !vscode.workspace.workspaceFolders && !vscode.window.visibleTextEditors.length, 'Use an empty, isolated extension test host');
  await extension.activate();
  const document = await vscode.workspace.openTextDocument({
    language: 'rust',
    content: 'fn preview() { illuminate(); }\nfn illuminate() {}\n'
  });
  const editor = await vscode.window.showTextDocument(document);
  try {
    editor.selection = new vscode.Selection(1, 0, 1, document.lineAt(1).text.length);
    await vscode.commands.executeCommand('codethread.selection');
  } finally {
    if (vscode.window.activeTextEditor === editor)
      await vscode.commands.executeCommand('workbench.action.revertAndCloseActiveEditor');
  }
};
