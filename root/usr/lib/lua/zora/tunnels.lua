-- zora/tunnels.lua — Extensible multi-tunnel & ingress provider registry (Lua 5.1)
local M = { providers = {}, order = {} }
local S = { wg = nil, exec = nil, fs = nil, probes = nil }
local ok_fs, nixio_fs = pcall(require, "nixio.fs"); if not ok_fs then nixio_fs = nil end
local ok_json, jsonc = pcall(require, "luci.jsonc"); if not ok_json then jsonc = nil end
local ts_cache = { ts = 0, data = nil }

local trim, exec_cmd, exists, any_exists, read_file, list_dir
local proc_running, uci_get, parse_json, mk
local probe_wireguard, probe_tailscale, probe_zerotier, probe_socks_http, probe_https_proxy

trim = function(s) return type(s) == "string" and (s:match("^%s*(.-)%s*$") or "") or "" end

exec_cmd = function(cmd)
	if type(S.exec) == "function" then local o = S.exec(cmd); return type(o) == "string" and o or "" end
	local p = io.popen(cmd .. " 2>/dev/null", "r")
	if not p then return "" end
	local o = p:read("*a") or ""; p:close(); return o
end

exists = function(path)
	if not path or path == "" then return false end
	if S.probes and type(S.probes.exists) == "function" then return S.probes.exists(path) == true end
	if S.fs then
		if type(S.fs.access) == "function" then return S.fs.access(path) and true or false end
		if type(S.fs.stat) == "function" then return S.fs.stat(path) ~= nil end
		return false
	end
	if nixio_fs then return nixio_fs.access(path) and true or false end
	local f = io.open(path, "r"); if f then f:close(); return true end
	return false
end

any_exists = function(paths)
	for i = 1, #paths do if exists(paths[i]) then return true end end
	return false
end

read_file = function(path)
	if not path or path == "" then return nil end
	if S.fs then return type(S.fs.readfile) == "function" and S.fs.readfile(path) or nil end
	if nixio_fs then return nixio_fs.readfile(path) end
	local f = io.open(path, "r"); if not f then return nil end
	local d = f:read("*a"); f:close(); return d
end

list_dir = function(path)
	local out = {}
	local it = (S.fs and type(S.fs.dir) == "function" and S.fs.dir(path)) or (not S.fs and nixio_fs and nixio_fs.dir(path))
	if type(it) == "function" then for n in it do out[#out + 1] = n end
	elseif type(it) == "table" then for i = 1, #it do out[#out + 1] = it[i] end end
	return out
end

proc_running = function(name)
	if S.probes and type(S.probes.proc_running) == "function" then return S.probes.proc_running(name) == true end
	return exec_cmd("pidof " .. name):match("%d+") ~= nil
end

uci_get = function(key)
	if S.probes and type(S.probes.uci_get) == "function" then return trim(S.probes.uci_get(key) or "") end
	return trim(exec_cmd("uci -q get " .. key))
end

parse_json = function(raw)
	if type(raw) ~= "string" or raw == "" or not jsonc then return nil end
	local ok, t = pcall(jsonc.parse, raw)
	return (ok and type(t) == "table") and t or nil
end

mk = function(id, kind, label, managed, e)
	e = e or {}
	return {
		id = id, kind = kind, label = label,
		installed = e.installed == true, running = e.running == true, managed = managed == true,
		engine = e.engine or "", interface = e.interface or "", listen = e.listen or "",
		peer_count = tonumber(e.peer_count) or 0, online_peers = tonumber(e.online_peers) or 0,
		ips = type(e.ips) == "table" and e.ips or {}, detail = e.detail or "",
	}
end

probe_wireguard = function()
	local d = S.wg and type(S.wg.get) == "function" and S.wg.get() or nil
	local port = d and d.listen_port and tostring(d.listen_port) or ""
	return mk("wireguard", "vpn", "WireGuard", true, {
		installed = d and d.success == true, running = d and d.service_running == true,
		engine = d and d.engine or "", interface = (d and d.interface and d.interface ~= "") and d.interface or "wg0",
		listen = port ~= "" and ("UDP :" .. port) or "",
		peer_count = (d and type(d.peers) == "table") and #d.peers or 0,
		online_peers = d and d.online_peers or 0, ips = d and d.addresses or {}, detail = d and d.version or "",
	})
end

probe_tailscale = function()
	local inst = any_exists({ "/usr/sbin/tailscaled", "/usr/bin/tailscaled", "/usr/bin/tailscale", "/etc/init.d/tailscale" })
	local run = exists("/sys/class/net/tailscale0") or (inst and proc_running("tailscaled"))
	local ips, peers, online, detail = {}, 0, 0, ""
	if run then
		inst = true
		for line in exec_cmd("ip -o -4 addr show dev tailscale0"):gmatch("[^\r\n]+") do
			local ip = line:match("inet%s+([%d%.]+)"); if ip then ips[#ips + 1] = ip end
		end
		if any_exists({ "/usr/bin/tailscale", "/usr/sbin/tailscale" }) then
			local now, st = os.time(), nil
			if now - ts_cache.ts < 10 and ts_cache.data then st = ts_cache.data
			else st = parse_json(exec_cmd("tailscale status --json")); if st then ts_cache = { ts = now, data = st } end end
			if st then
				for _, p in pairs(type(st.Peer) == "table" and st.Peer or {}) do
					peers = peers + 1; if type(p) == "table" and p.Online == true then online = online + 1 end
				end
				if type(st.Self) == "table" then
					detail = type(st.Self.DNSName) == "string" and st.Self.DNSName:gsub("%.$", "") or ""
					if #ips == 0 and type(st.Self.TailscaleIPs) == "table" then
						for i = 1, #st.Self.TailscaleIPs do
							local v = st.Self.TailscaleIPs[i]
							if type(v) == "string" and v:match("^%d+%.%d+%.%d+%.%d+$") then ips[#ips + 1] = v end
						end
					end
				end
				if detail == "" and type(st.CurrentTailnet) == "table" then detail = st.CurrentTailnet.Name or "" end
			end
		end
	end
	return mk("tailscale", "mesh", "Tailscale", false, {
		installed = inst, running = run, engine = inst and "tailscaled" or "",
		interface = run and "tailscale0" or "", peer_count = peers, online_peers = online, ips = ips, detail = detail,
	})
end

probe_zerotier = function()
	local inst = any_exists({ "/usr/bin/zerotier-one", "/usr/sbin/zerotier-one", "/etc/init.d/zerotier" })
	local ifaces, seen, ips, entries = {}, {}, {}, list_dir("/sys/class/net")
	for i = 1, #entries do if entries[i]:match("^zt") then seen[entries[i]] = true; ifaces[#ifaces + 1] = entries[i] end end
	local run = (#ifaces > 0) or (inst and proc_running("zerotier-one"))
	if run then
		inst = true
		for line in exec_cmd("ip -o -4 addr show"):gmatch("[^\r\n]+") do
			local ifn, ip = line:match("^%d+:%s+(zt[^%s:@]+)%s+inet%s+([%d%.]+)")
			if ifn and ip then
				if not seen[ifn] then seen[ifn] = true; ifaces[#ifaces + 1] = ifn end
				ips[#ips + 1] = ip
			end
		end
	end
	return mk("zerotier", "mesh", "ZeroTier", false, {
		installed = inst, running = run, engine = inst and "zerotier-one" or "",
		interface = table.concat(ifaces, ","), ips = ips,
		detail = #ifaces > 0 and (tostring(#ifaces) .. (#ifaces == 1 and " network" or " networks")) or "",
	})
end

probe_socks_http = function()
	local e = {}
	if any_exists({ "/usr/bin/microsocks", "/usr/sbin/microsocks", "/etc/init.d/microsocks", "/etc/config/microsocks" }) then
		local run, port = proc_running("microsocks"), uci_get("microsocks.@microsocks[0].port")
		if port == "" then port = (read_file("/etc/config/microsocks") or ""):match("option%s+port%s+['\"]?(%d+)") or "" end
		e = { installed = true, running = run, engine = "microsocks",
			listen = port ~= "" and (":" .. port) or (run and ":1080" or ""), detail = run and "SOCKS5" or "" }
	elseif exists("/etc/sing-box/config.json") then
		local raw, port, proto = read_file("/etc/sing-box/config.json") or "", "", ""
		local sb = parse_json(raw)
		if sb and type(sb.inbounds) == "table" then
			for i = 1, #sb.inbounds do
				local ib = sb.inbounds[i]
				if type(ib) == "table" and (ib.type == "socks" or ib.type == "http" or ib.type == "mixed") then
					proto, port = ib.type, ib.listen_port and tostring(ib.listen_port) or ""; break
				end
			end
		else
			for _, t in ipairs({ "mixed", "socks", "http" }) do
				local b = raw:match('"type"%s*:%s*"' .. t .. '"[^}]*')
				if b then proto, port = t, b:match('"listen_port"%s*:%s*(%d+)') or ""; break end
			end
		end
		if proto ~= "" then
			e = { installed = true, running = proc_running("sing-box"), engine = "sing-box",
				listen = port ~= "" and (":" .. port) or "", detail = proto:upper() }
		end
	end
	if not e.installed and exists("/etc/honk/config.dae") then
		local raw = read_file("/etc/honk/config.dae") or ""
		for _, k in ipairs({ "mixed_port", "socks_port", "http_port" }) do
			local port = raw:match(k .. "%s*:%s*(%d+)")
			if port then
				e = { installed = true, running = proc_running("honk-core") or proc_running("honk"),
					engine = "honk", listen = ":" .. port, detail = k:gsub("_port$", ""):upper() }
				break
			end
		end
	end
	return mk("socks_http", "proxy_inbound", "SOCKS5 / HTTP", false, e)
end

probe_https_proxy = function()
	local e = {}
	local lucky_has = any_exists({ "/usr/bin/lucky", "/usr/sbin/lucky", "/etc/init.d/lucky", "/etc/config/lucky" })
	local lucky_run = proc_running("lucky")
	if lucky_has or lucky_run then
		local port = uci_get("lucky.@lucky[0].AdminWebPort")
		e = { installed = true, running = lucky_run, engine = "lucky",
			listen = port ~= "" and (":" .. port) or ":1443", detail = "Reverse Proxy" }
	else
		for _, it in ipairs({
			{ "nginx", { "/usr/sbin/nginx", "/usr/bin/nginx", "/etc/init.d/nginx" } },
			{ "haproxy", { "/usr/sbin/haproxy", "/usr/bin/haproxy", "/etc/init.d/haproxy" } },
		}) do
			if any_exists(it[2]) then
				local run = proc_running(it[1])
				e = { installed = true, running = run, engine = it[1], listen = run and ":443" or "", detail = "Reverse Proxy" }
				break
			end
		end
	end
	return mk("https_proxy", "proxy_inbound", "HTTPS / Reverse Proxy", false, e)
end

function M.setup(opts)
	opts = opts or {}
	S = { wg = opts.wg, exec = opts.exec, fs = opts.fs, probes = opts.probes }
	ts_cache = { ts = 0, data = nil }
end

function M.register(id, fn)
	if type(id) ~= "string" or id == "" or type(fn) ~= "function" then return false end
	if not M.providers[id] then M.order[#M.order + 1] = id end
	M.providers[id] = fn
	return true
end

function M.snapshot()
	local list, installed, active = {}, 0, 0
	for i = 1, #M.order do
		local id = M.order[i]
		local fn = (S.probes and type(S.probes[id]) == "function") and S.probes[id] or M.providers[id]
		local ok, res = pcall(fn)
		local p = (ok and type(res) == "table") and res or mk(id, "unknown", id, false)
		p.id, p.installed, p.running = p.id or id, p.installed == true, p.running == true
		if p.installed then installed = installed + 1 end
		if p.running then active = active + 1 end
		list[#list + 1] = p
	end
	return { success = true, running = true, providers = list, summary = { installed = installed, active = active } }
end

function M.active_ids()
	local snap, ids = M.snapshot(), {}
	for i = 1, #snap.providers do
		local p = snap.providers[i]
		if p.installed or p.running then ids[#ids + 1] = p.id end
	end
	return ids
end

M.register("wireguard", probe_wireguard)
M.register("tailscale", probe_tailscale)
M.register("zerotier", probe_zerotier)
M.register("socks_http", probe_socks_http)
M.register("https_proxy", probe_https_proxy)
return M
