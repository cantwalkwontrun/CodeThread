-- Pass a built CodeThread executable as the first argument. The resulting
-- window should contain two functions from the unsaved Rust buffer.
vim.g.codethread_exe = assert(arg[1])
assert(vim.fn.executable(arg[1]) == 1)
dofile('ide/neovim/plugin/codethread.lua')
vim.bo.filetype = 'rust'
vim.api.nvim_buf_set_lines(0, 0, -1, false, {'fn preview() { illuminate(); }','fn illuminate() {}'})
vim.cmd('CodeThreadBuffer')
-- Allow the asynchronous stdin writer to finish before the test host exits.
vim.wait(2000)
