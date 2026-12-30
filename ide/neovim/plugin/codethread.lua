-- Load from init.lua with dofile, or put this file in your Neovim plugin directory.
-- vim.g.codethread_exe may be set before loading a standalone copy.
local script = debug.getinfo(1, 'S').source:sub(2)
local packaged = vim.fn.fnamemodify(script, ':p:h:h:h:h') .. '/CodeThread.exe'
local api = vim.api
local target, automatic, generation = nil, false, 0
local busy, queued = false, nil
local documents = {}
local function run(args, input, auto)
  if target and busy then
    if not queued or queued.auto or not auto then
      queued = {args = args, input = input, auto = auto}
    end
    return
  end
  local exe = vim.g.codethread_exe or packaged
  if vim.fn.executable(exe) ~= 1 then
    error('Set vim.g.codethread_exe to the full path of CodeThread.exe')
  end
  if target then
    table.insert(args, 1, target)
    table.insert(args, 1, '--refresh')
  end
  table.insert(args, 1, exe)
  local session = generation
  local connected = target ~= nil
  local ok, err = pcall(vim.system, args, { stdin = input, stdout = false, detach = true }, function(res)
    vim.schedule(function()
      if session ~= generation then return end
      local pending
      if connected then
        busy = false
        pending = queued
        queued = nil
      end
      if res.code ~= 0 and (not pending or not auto) then
        if not pending then automatic = false end
        vim.notify('CodeThread failed to open. ' .. (res.stderr or ''), vim.log.levels.ERROR)
      end
      if pending then run(pending.args, pending.input, pending.auto) end
    end)
  end)
  if not ok then error(err) end
  busy = connected
end

local function send(lines, newline, first_line, auto)
  local text = table.concat(lines, '\n')
  if not text:find('%S') then error('Choose a non-empty buffer or selection') end
  local name = vim.fn.expand('%:t')
  if vim.fn.fnamemodify(name, ':e') == '' then
    local ext = ({rust='rs', javascript='js', typescript='ts', python='py',
                  typescriptreact='tsx', javascriptreact='jsx', cs='cs'})[vim.bo.filetype]
    name = 'buffer.' .. (ext or vim.bo.filetype)
  end
  if first_line then name = 'selection-line-' .. first_line .. '.' .. vim.fn.fnamemodify(name, ':e') end
  if target then
    local buf = api.nvim_get_current_buf()
    if not documents[buf] then
      local nonce = table.concat({vim.fn.getpid(), generation, buf, vim.uv.hrtime()}, ':')
      documents[buf] = vim.fn.sha256(nonce):sub(1, 32)
    end
    name = 'ct-doc-' .. documents[buf] .. '/' .. name
  end
  run({'--editor-stdin', name}, text .. (newline and '\n' or ''), auto)
end

api.nvim_create_user_command('CodeThreadBuffer', function()
  send(api.nvim_buf_get_lines(0, 0, -1, false), vim.bo.endofline)
end, {desc = 'Visualise current buffer including unsaved changes'})

api.nvim_create_user_command('CodeThreadSelection', function(opts)
  local first, last = vim.fn.getpos("'<"), vim.fn.getpos("'>")
  if first[2] > 0 and opts.range == 0 then
    send(vim.fn.getregion(first, last, {
      type = vim.fn.visualmode(), exclusive = vim.o.selection == 'exclusive'
    }), false, first[2])
  elseif opts.range > 0 then
    send(api.nvim_buf_get_lines(0, opts.line1 - 1, opts.line2, false), false, opts.line1)
  else
    error('Make a visual selection or supply a line range')
  end
end, {range = true, desc = 'Visualise selected text or a range of lines'})

api.nvim_create_user_command('CodeThreadProject', function(opts)
  local root = opts.args
  if root == '' then
    root = vim.fs.root(0, {'.git', 'Cargo.toml', 'go.mod', 'package.json', 'pyproject.toml',
      'CMakeLists.txt', 'pom.xml', 'build.gradle', 'build.gradle.kts', '.idea', '.vscode', 'init.lua'})
      or vim.fn.getcwd()
  end
  root = vim.fn.fnamemodify(root, ':p')
  if vim.fn.isdirectory(root) == 0 then error('Choose a local project folder') end
  run({'--open', vim.fs.normalize(root)})
end, {nargs = '?', complete = 'dir', desc = 'Visualise the saved project or a chosen folder'})


api.nvim_create_user_command('CodeThreadLines', function(opts)
  send(api.nvim_buf_get_lines(0, opts.line1 - 1, opts.line2, false), false, opts.line1)
end, {range = true, desc = 'Visualise complete lines'})
api.nvim_create_user_command('CodeThreadConnect', function()
  local code = vim.fn.inputsecret('Paste CodeThread window code: ')
  if not code:match('^%d+%-%x+$') or #code:match('%x+$') ~= 32 then error('Invalid window code') end
  busy, queued = false, nil
  generation = generation + 1
  documents = {}
  target, automatic = code, false
end, {})
api.nvim_create_user_command('CodeThreadDisconnect', function() busy, queued = false, nil; generation = generation + 1; target, automatic = nil, false end, {})
api.nvim_create_user_command('CodeThreadAuto', function()
  if not target then error('Connect to a CodeThread window first') end
  automatic = not automatic
  if not automatic and queued and queued.auto then queued = nil end
  vim.notify('CodeThread refresh on save ' .. (automatic and 'enabled' or 'disabled'))
end, {})
local refresh = api.nvim_create_augroup('CodeThreadRefresh', {clear=true})
api.nvim_create_autocmd({'BufWipeout', 'BufFilePost'}, {
  group = refresh, callback = function(args) documents[args.buf] = nil end,
})
api.nvim_create_autocmd('BufWritePost', {
  group = refresh,
  callback = function(args)
    if automatic and target and args.buf == api.nvim_get_current_buf() then
      local lines = api.nvim_buf_get_lines(args.buf, 0, -1, false)
      if table.concat(lines, '\n'):find('%S') then send(lines, vim.bo[args.buf].endofline, nil, true) end
    end
  end,
})
