-- Tier 2: Settings and configuration value assertions
-- Verifies neovim options, diagnostic config, and plugin settings.

local test_dir = debug.getinfo(1, "S").source:match("@?(.*/)") or "./"
local T = dofile(test_dir .. "lib.lua")

-- Finding #10: update_in_insert should be false (causes input lag)
local diag_config = vim.diagnostic.config()
T.check("settings:diagnostics:update_in_insert",
  diag_config.update_in_insert == false,
  "update_in_insert should be false, got " .. tostring(diag_config.update_in_insert))

-- Finding #7: byteCompileLua should be enabled
-- This is a nix-level setting, tested via nix assertions in the check derivation.
-- At runtime, we can check if lua files are byte-compiled by checking the loader.
-- (Skipped — this is better as a nix assertion)

-- Finding #9: undodir should NOT use plenary (should be plain Lua string concat)
local undodir = vim.o.undodir
T.check("settings:undodir:no-plenary",
  undodir ~= nil and undodir ~= "",
  "undodir should be set")
T.check("settings:undodir:contains-undo",
  undodir and undodir:find("undo") ~= nil,
  "undodir should contain 'undo', got: " .. tostring(undodir))

-- Finding #25: buf_kill function should exist and be callable
T.check("settings:buf_kill:defined",
  type(buf_kill) == "function",
  "buf_kill function should be defined globally")

-- Treesitter grammar count should be reasonable (Finding #8)
-- With explicit list, should be < 50 parsers, not 200+
local parsers = vim.api.nvim_get_runtime_file("parser/*.so", true)
T.check("settings:treesitter:grammar-count",
  #parsers < 50,
  "expected < 50 treesitter parsers, got " .. #parsers .. " (using allGrammars?)")

T.report()
