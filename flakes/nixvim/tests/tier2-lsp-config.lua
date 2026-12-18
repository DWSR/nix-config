-- Tier 2: LSP runtime smoke.
-- Server-specific settings and attachments belong to tier-3 diagnostics checks.

local test_dir = debug.getinfo(1, "S").source:match("@?(.*/)") or "./"
local T = dofile(test_dir .. "lib.lua")

local ok = pcall(require, "lspconfig")
T.check("lsp:lspconfig-loadable", ok, "lspconfig should load without Lua errors")

T.report()
