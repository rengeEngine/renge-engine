-- Sets up Luau for this project: types, completion and errors as you type, for
-- the engine and for the scripts in it. Neovim reads this file on its own when
-- your config has `vim.o.exrc = true` (it asks once whether to trust it).
--
-- It needs luau-lsp (:MasonInstall luau-lsp) and Neovim 0.11 or newer. Keep the
-- folder open in Renge Engine while you work: what you save here shows up there
-- at once, and it keeps sourcemap.json up to date, which tells luau-lsp where
-- each script is in the game.
local root = vim.fs.dirname(vim.fs.abspath(debug.getinfo(1, "S").source:sub(2)))

vim.lsp.config("luau_lsp", {
	cmd = {
		"luau-lsp",
		"lsp",
		"--definitions=@renge=" .. root .. "/types/engine.d.luau",
		"--flag:LuauSolverV2=true",
		"--flag:DebugLuauUserDefinedClasses=true",
	},
	filetypes = { "luau" },
	root_dir = root,
	settings = {
		["luau-lsp"] = {
			sourcemap = { enabled = true, sourcemapFile = "sourcemap.json" },
			diagnostics = { strictDatamodelTypes = true },
			completion = { imports = { enabled = true } },
		},
	},
})
vim.lsp.enable("luau_lsp")
