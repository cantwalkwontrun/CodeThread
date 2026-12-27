# CodeThread for VS Code on Windows

Install the packaged VSIX using **Extensions → Install from VSIX**. In a trusted workspace open the Command Palette and run **CodeThread: Choose CodeThread.exe**. Select the executable from the extracted CodeThread desktop package.

The active file and selection commands pipe the current editor text directly into a new CodeThread window, including unsaved changes. The project command reads local files on disk from the selected folder or saved workspace. Each command sends a single snapshot. To reuse a window, choose Activity → Connect an editor → Enable IDE refresh in CodeThread. Run **CodeThread: Connect to window** in VS Code and paste the copied code. Optionally enable **Toggle refresh on save** for the active buffer. Disconnect to return to opening new windows.

The extension does not publish code. To change the desktop executable, use the same chooser again.
