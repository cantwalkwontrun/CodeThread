-- Run from the repository root with nvim --headless -u NONE -i NONE -n -l tools/Test-Neovim-bridge.lua
-- Exercise the real commands and save autocmd without sending data or launching a process.
local calls = {}
local code = '123-' .. string.rep('a', 32)
vim.fn.inputsecret = function() return code end
vim.g.codethread_exe = vim.v.progpath
vim.system = function(args, opts, done)
  assert(args[2] == '--refresh' and args[3] == code)
  assert(args[4] == '--editor-stdin' and args[5]:match('^ct%-doc%-%x+/buffer%.rs$'))
  calls[#calls + 1] = {input = opts.stdin, done = done, name = args[5]}
end
dofile('ide/neovim/plugin/codethread.lua')
vim.bo.filetype = 'rust'
local function save(text)
  vim.api.nvim_buf_set_lines(0, 0, -1, false, {text})
  vim.api.nvim_exec_autocmds('BufWritePost', {buffer = 0})
end
local function finish(i, status)
  calls[i].done({code = status})
  local flushed = false
  vim.schedule(function() flushed = true end)
  assert(vim.wait(500, function() return flushed end))
end
vim.cmd('CodeThreadConnect')
vim.cmd('CodeThreadAuto')
save('first')
save('middle')
save('latest')
assert(#calls == 1 and calls[1].input == 'first\n')
finish(1, 1)
assert(#calls == 2 and calls[2].input == 'latest\n')
save('discarded')
vim.cmd('CodeThreadDisconnect')
save('disconnected')
code = '456-' .. string.rep('b', 32)
vim.cmd('CodeThreadConnect')
vim.cmd('CodeThreadAuto')
save('new session')
finish(2, 1)
save('newest')
assert(#calls == 3 and calls[3].input == 'new session\n')
finish(3, 0)
assert(#calls == 4 and calls[4].input == 'newest\n')
finish(4, 0)
assert(calls[1].name == calls[2].name and calls[2].name ~= calls[3].name)
save('busy')
save('obsolete')
vim.cmd('CodeThreadAuto')
finish(5, 0)
assert(#calls == 5)
vim.cmd('CodeThreadAuto')
save('manual')
vim.cmd('CodeThreadBuffer')
save('obsolete again')
vim.cmd('CodeThreadAuto')
finish(6, 0)
assert(#calls == 7 and calls[7].input == 'manual\n')
finish(7, 0)
vim.cmd('enew!')
vim.bo.filetype = 'rust'
vim.api.nvim_buf_set_lines(0, 0, -1, false, {'another'})
vim.cmd('CodeThreadBuffer')
assert(calls[7].name ~= calls[8].name)
local errors = {}
vim.notify = function(message, level)
  if level == vim.log.levels.ERROR then errors[#errors + 1] = message end
end
vim.cmd('CodeThreadAuto')
save('queued after manual')
assert(#calls == 8)
finish(8, 1)
assert(#errors == 1 and errors[1]:find('CodeThread failed to open', 1, true))
assert(#calls == 9 and calls[9].input == 'queued after manual\n')
finish(9, 0)
save('still automatic')
assert(#calls == 10 and calls[10].input == 'still automatic\n')
finish(10, 0)
print('Neovim save ordering, document identity, auto disable and reconnect passed')
