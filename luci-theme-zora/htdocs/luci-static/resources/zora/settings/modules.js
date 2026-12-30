'use strict';
'require baseclass';
'require zora.dom as dom';
'require zora.i18n as zi18n';
'require zora.rpc as zrpc';
'require zora.ui_controls as zui';
'require zora.settings.shared as S';

var esc = S.esc, safeCall = S.safeCall, toast = S.toast, L = S.L, zConfirm = S.zConfirm, gEl = S.gEl;

function asArray(v) { return Array.isArray(v) ? v : []; }
function asObject(v) { return (v && typeof v === 'object' && !Array.isArray(v)) ? v : {}; }
function moduleIdOf(m) { return String((m && (m.id || m.module || m.module_id)) || '').trim(); }
function manifestOf(m) { return asObject((m && (m.manifest || m.manifest_summary || m.meta)) || m); }
function moduleKind(m) {
	var mf = manifestOf(m), k = String((m && (m.kind || m.type)) || mf.kind || '').trim().toLowerCase();
	return k === 'l2' ? 'L2' : (k === 'l1' ? 'L1' : '');
}
function moduleActions(m, key) {
	var mf = manifestOf(m);
	var src = (m && Array.isArray(m[key])) ? m[key] : (Array.isArray(mf[key]) ? mf[key] : []);
	return asArray(src).map(function(x) { return String(x || '').trim(); }).filter(Boolean);
}
function moduleLimits(m) {
	var mf = manifestOf(m);
	return asObject((m && m.limits) || mf.limits || {});
}
function moduleUiEntry(m) {
	var mf = manifestOf(m);
	return String((m && (m.ui_entry || m.uiEntry)) || mf.ui_entry || '').trim();
}
function moduleIsUnsigned(m) {
	if (!m) return true;
	if (m.unsigned === true || m.signed === false || m.verified === false) return true;
	return !(m.verified === true || m.signed === true);
}
function moduleEnabledState(m) {
	if (!m) return null;
	if (typeof m.enabled === 'boolean') return m.enabled;
	if (typeof m.active === 'boolean') return m.active;
	var st = String(m.status || m.state || '').trim().toLowerCase();
	if (!st) return null;
	if (st === 'disabled' || st === 'stopped' || st === 'inactive') return false;
	if (st === 'enabled' || st === 'running' || st === 'active' || st === 'ready') return true;
	return null;
}
function responseError(res, fallback) {
	var e = (res && typeof res === 'object') ? (res.error || res.message || res.status || res.state || res.detail) : '';
	e = String(e == null ? '' : e).trim();
	return e || fallback;
}
function normalizeModuleList(res) {
	var fallback = L('模块列表不可用', 'Module list unavailable');
	if (Array.isArray(res)) return { ok: true, modules: res };
	if (!res || typeof res !== 'object') return { ok: false, modules: [], error: fallback };
	if (res.success === false || res.ok === false) return { ok: false, modules: [], error: responseError(res, fallback) };
	var list = Array.isArray(res.modules) ? res.modules : (Array.isArray(res.items) ? res.items : null);
	if (!list) return { ok: false, modules: [], error: responseError(res, fallback) };
	return { ok: true, modules: list };
}
function findModule(ctrl, id) {
	var list = asArray(ctrl && ctrl.modulesData && ctrl.modulesData.modules);
	for (var i = 0; i < list.length; i++) {
		if (moduleIdOf(list[i]) === id) return list[i];
	}
	return null;
}
function isSafeUiUrl(url, id) {
	var u = String(url || '').trim();
	if (!u || u.charAt(0) !== '/' || u.charAt(1) === '/') return false;
	if (/[\s\\\u0000-\u001f?#]/.test(u)) return false;
	var encId = '';
	if (id != null && String(id) !== '') {
		var sid = String(id);
		if (!/^[a-z0-9][a-z0-9._-]{0,63}$/.test(sid)) return false;
		encId = encodeURIComponent(sid);
	} else {
		var mm = /^\/api\/v1\/modules\/([^\/]+)\//.exec(u);
		if (!mm) return false;
		try { var did = decodeURIComponent(mm[1]); } catch (e) { return false; }
		if (!/^[a-z0-9][a-z0-9._-]{0,63}$/.test(did)) return false;
		encId = mm[1];
	}
	var prefix = '/api/v1/modules/' + encId + '/';
	if (u.indexOf(prefix) !== 0) return false;
	var rest = u.slice(prefix.length);
	if (!rest) return false;
	var segs = rest.split('/');
	for (var i = 0; i < segs.length; i++) {
		var seg = segs[i];
		if (!seg) return false;
		var dec;
		try { dec = decodeURIComponent(seg); } catch (e) { return false; }
		if (!dec || dec === '.' || dec === '..' || dec.indexOf('..') !== -1) return false;
		if (/[\s\\?#\u0000-\u001f]/.test(dec)) return false;
		if (/\.svg$/i.test(dec)) return false;
	}
	return true;
}
function utf8ByteLength(str) {
	var bytes = 0;
	for (var i = 0; i < str.length; i++) {
		var code = str.charCodeAt(i);
		if (code < 0x80) bytes += 1;
		else if (code < 0x800) bytes += 2;
		else if (code >= 0xd800 && code <= 0xdbff && i + 1 < str.length) { bytes += 4; i++; }
		else bytes += 3;
	}
	return bytes;
}
function isPlainObject(v) {
	if (!v || typeof v !== 'object' || Array.isArray(v)) return false;
	if (Object.prototype.toString.call(v) !== '[object Object]') return false;
	var proto = Object.getPrototypeOf(v);
	return proto === null || Object.getPrototypeOf(proto) === null;
}
function isSafeModuleAction(action) {
	var s = String(action || '');
	if (!s || s.length > 64 || s.indexOf('..') !== -1) return false;
	return /^[a-z0-9][a-z0-9._:-]*$/.test(s);
}
function renderActionPills(list, emptyText) {
	if (!list.length) return '<span class="zora-muted-note">' + esc(emptyText) + '</span>';
	return list.map(function(a) { return '<span class="badge-pill mono" style="font-size:10.5px;">' + esc(a) + '</span>'; }).join(' ');
}
function buildModuleCard(m, idx) {
	var id = moduleIdOf(m);
	if (!id) return '';
	var mf = manifestOf(m), kind = moduleKind(m);
	var name = String(m.name || m.title || mf.name || mf.title || id);
	var desc = String(m.description || m.desc || mf.description || mf.desc || '');
	var version = String(m.version || mf.version || '');
	var enabled = moduleEnabledState(m);
	var rawStatus = String(m.status || m.state || '').trim();
	var enabledText = enabled === true ? L('已启用', 'Enabled') : (enabled === false ? L('已禁用', 'Disabled') : (rawStatus || L('未知', 'Unknown')));
	var statusText = (rawStatus && enabledText.toLowerCase() !== rawStatus.toLowerCase()) ? (enabledText + ' · ' + rawStatus) : enabledText;
	var enabledCls = enabled === true ? 'is-ok' : (enabled === false ? 'is-warn' : '');
	var unsigned = moduleIsUnsigned(m);
	var readActs = moduleActions(m, 'read_actions');
	var writeActs = moduleActions(m, 'write_actions');
	var limits = moduleLimits(m);
	var limitBits = [];
	if (limits.mem_mb != null) limitBits.push(L('内存 ≤ ' + limits.mem_mb + ' MB', 'Memory ≤ ' + limits.mem_mb + ' MB'));
	if (limits.rpc_timeout_ms != null) limitBits.push('RPC ' + limits.rpc_timeout_ms + ' ms');
	if (limits.job_timeout_ms != null) limitBits.push(L('任务 ' + limits.job_timeout_ms + ' ms', 'Job ' + limits.job_timeout_ms + ' ms'));
	var hasUi = !!(moduleUiEntry(m) || m.ui_url || m.uiUrl);
	var actionBtns = '';
	if (enabled !== true) actionBtns += '<button type="button" class="btn-tactile is-sm" data-mod-action="enable" data-mod-id="' + esc(id) + '">' + esc(L('启用', 'Enable')) + '</button>';
	if (enabled !== false) actionBtns += '<button type="button" class="btn-tactile is-sm" data-mod-action="disable" data-mod-id="' + esc(id) + '">' + esc(L('禁用', 'Disable')) + '</button>';
	actionBtns += '<button type="button" class="btn-tactile is-sm" data-mod-action="reload" data-mod-id="' + esc(id) + '">' + esc(L('重载', 'Reload')) + '</button>';
	if (hasUi) actionBtns += '<button type="button" class="btn-tactile is-sm is-primary" data-mod-ui="' + esc(id) + '">' + esc(L('打开界面', 'Open UI')) + '</button>';
	var statusDetail = String(m.status_detail || m.error || m.last_error || '');
	return '<article class="bento-card zora-set-card" data-module-card="' + esc(id) + '" style="grid-column:1 / -1;">' +
		'<div class="card-head">' +
			'<div style="min-width:0;flex:1;">' +
				'<div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">' +
					'<h2 class="card-title">' + esc(name) + '</h2>' +
					(kind ? '<span class="badge-pill mono is-accent">' + esc(kind) + '</span>' : '') +
					'<span class="badge-pill ' + enabledCls + '">' + esc(statusText) + '</span>' +
					(unsigned ? '<span class="badge-pill is-warn">' + esc(L('未签名', 'Unsigned')) + '</span>' : '<span class="badge-pill is-ok">' + esc(L('已签名', 'Signed')) + '</span>') +
					(version ? '<span class="badge-pill mono">v' + esc(version) + '</span>' : '') +
				'</div>' +
				'<p class="zora-card-desc mono" style="font-size:11.5px;">' + esc(id) + (desc ? (' · ' + esc(desc)) : '') + '</p>' +
			'</div>' +
			'<div class="zora-btn-row">' + actionBtns + '</div>' +
		'</div>' +
		'<div class="zora-set-stack" style="gap:8px;">' +
			'<div style="display:flex;align-items:center;gap:6px;flex-wrap:wrap;font-size:12px;">' +
				'<span class="zora-field-label" style="margin:0;">' + esc(L('读取权限', 'Read')) + '</span>' + renderActionPills(readActs, L('无', 'None')) +
				'<span class="zora-field-label" style="margin:0 0 0 8px;">' + esc(L('写入权限', 'Write')) + '</span>' + renderActionPills(writeActs, L('无', 'None')) +
			'</div>' +
			'<div class="zora-muted-note mono" style="font-size:11.5px;">' + esc(limitBits.length ? limitBits.join(' · ') : L('未声明资源限制', 'No resource limits declared')) + '</div>' +
			(statusDetail ? '<div class="zora-muted-note mono" style="font-size:11.5px;color:var(--danger);">' + esc(statusDetail) + '</div>' : '') +
		'</div>' +
	'</article>';
}

return baseclass.extend({
	renderModules: function(silent) {
		var self = this;
		if (this._destroyed) return Promise.resolve();
		if (!silent && this.bodyEl) this.bodyEl.innerHTML = zui.skeletonSettingsGridHtml();
		if (typeof zrpc.callModuleList !== 'function') {
			this.modulesData = { available: false, modules: [], error: L('模块列表 RPC 不可用', 'Module list RPC unavailable') };
			this.paintModules();
			return Promise.resolve();
		}
		return safeCall(zrpc.callModuleList()).then(function(res) {
			if (self._destroyed || self.section !== 'modules') return;
			var parsed = normalizeModuleList(res);
			if (!parsed.ok) {
				self.modulesData = { available: false, modules: [], error: parsed.error || L('模块列表不可用', 'Module list unavailable') };
				self.paintModules();
				return;
			}
			var mods = parsed.modules;
			var statusJobs = mods.map(function(m) {
				var id = moduleIdOf(m);
				if (!id || typeof zrpc.callModuleStatus !== 'function') return Promise.resolve(null);
				return safeCall(zrpc.callModuleStatus(id)).then(function(st) {
					if (self._destroyed || self.section !== 'modules') return null;
					if (!st || typeof st !== 'object' || st.success === false || st.ok === false) return null;
					return { id: id, status: st };
				});
			});
			return Promise.all(statusJobs).then(function(statuses) {
				if (self._destroyed || self.section !== 'modules') return;
				var byId = {};
				statuses.forEach(function(item) { if (item && item.id) byId[item.id] = item.status; });
				var merged = mods.map(function(m) {
					var id = moduleIdOf(m), st = byId[id] || {};
					var statusObj = asObject(st.status && typeof st.status === 'object' ? st.status : (st.module && typeof st.module === 'object' ? st.module : st));
					var out = Object.assign({}, m);
					Object.keys(statusObj).forEach(function(k) {
						if (k === 'success' || k === 'ok') return;
						if (out[k] == null || k === 'enabled' || k === 'status' || k === 'state') out[k] = statusObj[k];
					});
					if (out.status == null && statusObj.state != null) out.status = statusObj.state;
					return out;
				});
				self.modulesData = { available: true, modules: merged, error: '' };
				self.paintModules();
			});
		});
	},

	paintModules: function() {
		this.closeModuleViewer();
		if (this._destroyed || !this.bodyEl) return;
		var self = this, d = this.modulesData || { available: false, modules: [], error: '' };
		var bodyHtml = '';
		if (!d.available) {
			bodyHtml = '<article class="bento-card zora-set-card" id="zora-modules-unavailable" style="grid-column:1 / -1;">' +
				'<div class="card-head"><div><h2 class="card-title">' + esc(L('模块', 'Modules')) + '</h2>' +
				'<p class="zora-card-desc">' + esc(L('模块 broker 暂不可用，请检查后端状态或重试。', 'Module broker unavailable. Check backend status or retry.')) + '</p></div>' +
				'<button type="button" class="btn-tactile" data-mod-retry="1">' + esc(L('重试', 'Retry')) + '</button></div>' +
				(d.error ? '<div class="zora-muted-note mono" style="font-size:11.5px;color:var(--danger);">' + esc(d.error) + '</div>' : '') +
				'</article>';
		} else if (!d.modules.length) {
			bodyHtml = '<article class="bento-card zora-set-card" id="zora-modules-empty" style="grid-column:1 / -1;">' +
				'<div class="card-head"><div><h2 class="card-title">' + esc(L('模块', 'Modules')) + '</h2>' +
				'<p class="zora-card-desc">' + esc(L('尚未安装任何 L1 / L2 模块。', 'No L1 / L2 modules are installed yet.')) + '</p></div>' +
				'<button type="button" class="btn-tactile" data-mod-retry="1">' + esc(L('刷新', 'Refresh')) + '</button></div>' +
				'</article>';
		} else {
			bodyHtml = d.modules.map(buildModuleCard).join('');
		}
		var viewerHtml =
			'<article class="bento-card zora-set-card" id="zora-mod-viewer-card" style="grid-column:1 / -1;" hidden>' +
				'<div class="card-head">' +
					'<div style="min-width:0;flex:1;">' +
						'<h2 class="card-title" id="zora-mod-viewer-title">' + esc(L('模块界面', 'Module UI')) + '</h2>' +
						'<p class="zora-card-desc">' + esc(L('隔离 CSP iframe（仅 allow-scripts，无 same-origin），通过 postMessage 桥接固定 broker。', 'Sandboxed CSP iframe (allow-scripts only, no same-origin) bridged to the fixed broker via postMessage.')) + '</p>' +
					'</div>' +
					'<button type="button" class="btn-tactile" id="zora-mod-viewer-close">' + esc(L('关闭', 'Close')) + '</button>' +
				'</div>' +
				'<div id="zora-mod-viewer-host"></div>' +
			'</article>';
		this.bodyEl.innerHTML = '<div class="zora-settings-grid">' + bodyHtml + viewerHtml + '</div>';
		this.bindModulesEvents();
	},

	bindModulesEvents: function() {
		var self = this;
		if (!this.bodyEl || this.bodyEl._zoraModulesBound) return;
		this.bodyEl._zoraModulesBound = true;
		this.bodyEl.addEventListener('click', function(ev) {
			if (self.section !== 'modules') return;
			var t = ev.target;
			if (!t || !t.closest) return;
			var retry = t.closest('[data-mod-retry]');
			if (retry) { ev.preventDefault(); self.renderModules(false); return; }
			var closeBtn = t.closest('#zora-mod-viewer-close');
			if (closeBtn) { ev.preventDefault(); self.closeModuleViewer(); return; }
			var uiBtn = t.closest('[data-mod-ui]');
			if (uiBtn) { ev.preventDefault(); self.openModuleViewer(uiBtn.getAttribute('data-mod-ui')); return; }
			var actBtn = t.closest('[data-mod-action]');
			if (actBtn) {
				ev.preventDefault();
				self.handleModuleAction(actBtn.getAttribute('data-mod-action'), actBtn.getAttribute('data-mod-id'));
			}
		});
	},

	handleModuleAction: function(action, id, path) {
		var self = this;
		var mod = findModule(this, String(id || ''));
		if (!mod || !action) return Promise.resolve();
		var run = function() {
			if (typeof zrpc.callModuleManage !== 'function') {
				toast(L('模块管理 RPC 不可用', 'Module manage RPC unavailable'), 'warn');
				return Promise.resolve();
			}
			return Promise.resolve(zrpc.callModuleManage(action, id, path ? String(path) : '')).then(function(res) {
				if (res && res.success === false) throw new Error(res.error || res.message || L('模块操作失败', 'Module action failed'));
				if (self._destroyed) return;
				toast(L('模块 ' + id + ' 已执行 ' + action, 'Module ' + id + ' ' + action + ' completed'), 'ok');
				if (self._activeModuleViewer) self.closeModuleViewer();
				return self.renderModules(true);
			}).catch(function(err) {
				if (self._destroyed) return;
				toast(L('模块操作失败: ', 'Module action failed: ') + ((err && err.message) || ''), 'danger');
			});
		};
		if (action === 'enable' && moduleIsUnsigned(mod)) {
			return zConfirm(
				L('警告：模块 ' + id + ' 未包含有效 Ed25519 签名。启用未签名模块将允许未经审核的代码在本机运行，请确认来源可信。', 'Warning: module ' + id + ' has no valid Ed25519 signature. Enabling an unsigned module allows unreviewed code to run on this router. Only continue if you trust the source.'),
				{ title: L('启用未签名模块？', 'Enable Unsigned Module?'), confirmText: L('我已了解风险，仍然启用', 'Enable Anyway'), danger: true }
			).then(function(ok) { if (!ok || self._destroyed || self.section !== 'modules') return; return run(); });
		}
		return run();
	},

	openModuleViewer: function(id) {
		var self = this, mod = findModule(this, String(id || ''));
		if (!mod) { toast(L('未找到模块', 'Module not found'), 'warn'); return; }
		var viewerCard = gEl('zora-mod-viewer-card'), host = gEl('zora-mod-viewer-host'), titleEl = gEl('zora-mod-viewer-title');
		if (!viewerCard || !host) return;
		var entry = moduleUiEntry(mod), rawUrl = String(mod.ui_url || mod.uiUrl || '').trim();
		if (entry.indexOf('ui/') === 0) entry = entry.slice(3);
		var url = rawUrl || (entry ? '/api/v1/modules/' + encodeURIComponent(moduleIdOf(mod)) + '/ui/' + entry.split('/').map(encodeURIComponent).join('/') : '');
		if (!isSafeUiUrl(url, moduleIdOf(mod))) {
			toast(L('模块 UI 地址无效或未提供', 'Module UI URL is missing or unsafe'), 'warn');
			return;
		}
		this.closeModuleViewer();
		var name = String(mod.name || mod.title || moduleIdOf(mod));
		if (titleEl) titleEl.textContent = name + ' · ' + L('模块界面', 'Module UI');
		var csp = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'none'; frame-src 'none'; form-action 'none'";
		host.innerHTML = '<iframe id="zora-mod-iframe" class="zora-mod-iframe" sandbox="allow-scripts" referrerpolicy="no-referrer" csp="' + esc(csp) + '" title="' + esc(name) + '" style="width:100%;min-height:320px;border:1px solid var(--hairline);border-radius:10px;background:var(--surface-1);"></iframe>';
		var iframe = gEl('zora-mod-iframe');
		if (iframe) iframe.src = url;
		viewerCard.hidden = false;
		this._activeModuleViewer = { id: moduleIdOf(mod), mod: mod, iframe: iframe };
		var onMessage = function(ev) {
			if (self._destroyed || self.section !== 'modules') return;
			var active = self._activeModuleViewer;
			if (!active || !active.iframe) return;
			var iframe = active.iframe;
			if (!(iframe.contentWindow && ev.source === iframe.contentWindow && ev.origin === "null")) return;
			var data = ev.data;
			if (!data || typeof data !== 'object' || data.type !== 'zora-module-request') return;
			var reqId = data.requestId;
			if (typeof reqId !== 'string' && typeof reqId !== 'number') return;
			var modId = String(data.moduleId || ''), action = String(data.action || '');
			var reply = function(ok, payload) {
				if (self._activeModuleViewer !== active || self._destroyed || self.section !== 'modules') return;
				if (!active.iframe || !active.iframe.contentWindow) return;
				var msg = { type: 'zora-module-response', requestId: reqId, ok: !!ok };
				if (ok) msg.data = payload;
				else msg.error = String(payload == null ? '' : payload);
				try { active.iframe.contentWindow.postMessage(msg, '*'); } catch (e) {}
			};
			if (modId !== active.id) { reply(false, 'Module mismatch'); return; }
			if (!isSafeModuleAction(action)) { reply(false, 'Invalid action'); return; }
			var params = data.params == null ? {} : data.params;
			if (!isPlainObject(params)) { reply(false, 'Invalid params'); return; }
			var paramsStr;
			try { paramsStr = JSON.stringify(params); } catch (e) { reply(false, 'Invalid params'); return; }
			if (typeof paramsStr !== 'string' || utf8ByteLength(paramsStr) > 1024 * 1024) { reply(false, 'Params too large'); return; }
			var readActs = moduleActions(active.mod, 'read_actions');
			var writeActs = moduleActions(active.mod, 'write_actions');
			if (readActs.indexOf(action) !== -1) {
				if (typeof zrpc.callModuleRead !== 'function') { reply(false, 'module_read RPC unavailable'); return; }
				Promise.resolve(zrpc.callModuleRead(active.id, action, paramsStr)).then(function(res) {
					if (res && res.success === false) throw new Error(res.error || res.message || 'module_read failed');
					reply(true, res);
				}).catch(function(err) { reply(false, (err && err.message) || 'module_read failed'); });
				return;
			}
			if (writeActs.indexOf(action) !== -1) {
				if (typeof zrpc.callModuleWrite !== 'function') { reply(false, 'module_write RPC unavailable'); return; }
				zConfirm(
					L('模块 ' + active.id + ' 请求执行写操作「' + action + '」，是否允许？', 'Module ' + active.id + ' requests write action "' + action + '". Allow?'),
					{ title: L('允许模块写操作？', 'Allow Module Write?'), confirmText: L('允许', 'Allow'), danger: true }
				).then(function(ok) {
					if (!ok || !(self._activeModuleViewer === active && !self._destroyed && self.section === 'modules')) {
						reply(false, 'Denied by administrator or viewer closed');
						return;
					}
					return Promise.resolve(zrpc.callModuleWrite(active.id, action, paramsStr)).then(function(res) {
						if (res && res.success === false) throw new Error(res.error || res.message || 'module_write failed');
						reply(true, res);
					});
				}).catch(function(err) { reply(false, (err && err.message) || 'module_write failed'); });
				return;
			}
			reply(false, 'Action not permitted: ' + action);
		};
		if (typeof window !== 'undefined' && window && typeof window.addEventListener === 'function') {
			window.addEventListener('message', onMessage);
			self._moduleMsgHandler = onMessage;
		}
	},

	closeModuleViewer: function() {
		if (this._moduleMsgHandler && typeof window !== 'undefined' && window && typeof window.removeEventListener === 'function') {
			try { window.removeEventListener('message', this._moduleMsgHandler); } catch (e) {}
		}
		this._moduleMsgHandler = null;
		this._activeModuleViewer = null;
		var host = gEl('zora-mod-viewer-host');
		if (host) host.innerHTML = '';
		var card = gEl('zora-mod-viewer-card');
		if (card) card.hidden = true;
	},

	stopModulesViewer: function() {
		this.closeModuleViewer();
	}
});
