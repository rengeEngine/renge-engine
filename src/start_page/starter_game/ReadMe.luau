--!strict
--[[
	How this game is put together

	SharedAssets.Shared
		Loader      Finds the services and runs them.
		Services    One folder for each feature, with a module for each side:
		              Data    loads and saves what players have
		              Coins   coins to pick up
		              Hud     puts the UI on the screen
		UI          What the UI looks like, a module for each component:
		              Hud           everything on the screen while playing
		              CoinCounter   the number of coins
		Modules     Tools any module can require:
		              Network   remotes, functions and local events
		              Signal    events within one side
		              Remotes   every message the game sends, in one list
		              Vide      the UI library: https://centau.github.io/vide
		Config      GameConfig: the numbers you tune
		            PlayerData: what is saved for each player
		Example     A blank service to copy
	ServerCode.Main                  Starts the server.
	DefaultPlayer.ClientCode.Main    Starts each client.
	World.Map                        The world.

	Adding a feature

	1. Copy Shared.Example into Shared.Services and rename the folder, say Shop.
	2. Rename its modules ShopServer and ShopClient. The endings matter: the
	   Loader runs names ending in Server on the server, Client on the clients.
	3. Set up in Init. Use other services in Start.
	4. If the two sides need to talk, add the message to Shared.Modules.Remotes.
	5. If it has something to save, add it to Shared.Config.PlayerData.
	6. If it has something to show, add a component to Shared.UI and list it in
	   Hud.

	Never trust what a client sends: check it on the server, as CoinsServer
	does by counting the coins itself.

	Types

	Every script is --!strict. Give each message its types in Remotes and each
	saved value its type in PlayerData, and a mistake shows up while you write.

	Writing it in Neovim

	File > Save as Project Folder, with "Set up for Neovim" on. Then open that
	folder in Neovim and keep it open here too: what you save in one shows up
	in the other. docs/NEOVIM.md has the rest.
]]
return nil
