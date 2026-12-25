--!strict
-- What a ...Server or ...Client module returns. Both functions are optional.
export type Service = {
	Init: ((self: Service) -> ())?,
	Start: ((self: Service) -> ())?,
}

return function()
	local Frame = game:GetService("Frame")
	local SharedAssets = game:GetService("SharedAssets")

	local stubTemplate = script:WaitForChild("StubTemplate")

	if Frame:IsServer() then
		local ServerAssets = game:GetService("ServerAssets")

		local servicesFolder: Instance = ServerAssets:FindFirstChild("servicesServer") :: any
		if not servicesFolder then
			servicesFolder = Instance.new("Folder")
			servicesFolder.Name = "servicesServer"
			servicesFolder.Parent = ServerAssets
		end

		local loadedModules: { [string]: Service } = {}

		for i, v in pairs(SharedAssets.Shared.Services:GetChildren()) do
			for u, d in pairs(v:GetChildren()) do
				if d:IsA("ModuleScript") and d.Name:match("Server$") then
					local originalParent = v
					local moduleName = d.Name

					print("[Loader] Moving", d:GetFullName(), "to", servicesFolder:GetFullName())
					d.Parent = servicesFolder

					local stub = stubTemplate:Clone() :: any
					stub.Name = moduleName
					stub.Target.Value = d
					stub.Parent = originalParent

					local ok, mod = pcall(require :: any, d)
					if ok then
						print("[Loader] Required", moduleName)
						local service: Service = mod
						loadedModules[moduleName] = service
						if service.Init then
							print("[Loader] Initializing", moduleName)
							service:Init()
						end
					else
						warn("[Loader] Failed to require", d:GetFullName(), mod)
					end
				end
			end
		end

		for name, mod in pairs(loadedModules) do
			if mod.Start then
				print("[Loader] Starting", name)
				mod:Start()
			end
		end

		print("[Loader] Server init complete")
	else
		local loadedModules: { [string]: Service } = {}

		for i, v in pairs(SharedAssets.Shared.Services:GetChildren()) do
			for u, d in pairs(v:GetChildren()) do
				if d:IsA("ModuleScript") and d.Name:match("Client$") then
					print("[Loader] Requiring", d:GetFullName())
					local ok, mod = pcall(require :: any, d)
					if ok then
						local service: Service = mod
						loadedModules[d.Name] = service
						if service.Init then
							print("[Loader] Initializing", d.Name)
							service:Init()
						end
					else
						warn("[Loader] Failed to require", d:GetFullName(), mod)
					end
				end
			end
		end

		for name, mod in pairs(loadedModules) do
			if mod.Start then
				print("[Loader] Starting", name)
				mod:Start()
			end
		end

		print("[Loader] Client init complete")
	end
end
