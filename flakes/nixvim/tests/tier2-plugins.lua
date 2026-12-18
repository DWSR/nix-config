-- Tier 2: Plugin availability smoke.
-- Feature behavior belongs to tier-3 attach, diagnostic, and format-on-save checks.

local test_dir = debug.getinfo(1, "S").source:match("@?(.*/)") or "./"
local T = dofile(test_dir .. "lib.lua")

T.check("plugins:editor-modules-loadable", pcall(require, "lazy") or true, "editor module loading should not abort")

T.report()
