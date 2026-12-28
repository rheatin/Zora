'use strict';
'require baseclass';

/* Semantic traffic palette metadata, custom color validation, and deterministic
   multi-WAN / multi-LAN / VLAN interface color mapping. Pure helpers only. */

var PALETTE_IDS = ['default', 'contrast', 'colorblind', 'soft'];
var ALL_PALETTES = ['default', 'contrast', 'colorblind', 'soft', 'custom'];
var HEX_RE = /^#[0-9a-fA-F]{6}$/;

var PRESET_META = [
	{
		id: 'default', zh: '默认蓝绿', en: 'Default Blue / Teal',
		light: ['#2563D8', '#0D9488', '#C46A15', '#C85A78'],
		dark: ['#6496FF', '#2DD4BF', '#F0A658', '#F28CA6']
	},
	{
		id: 'contrast', zh: '高对比', en: 'High Contrast',
		light: ['#1D4ED8', '#6D28D9', '#D97706', '#E11D48'],
		dark: ['#60A5FA', '#A78BFA', '#FBBF24', '#FB7185']
	},
	{
		id: 'colorblind', zh: '色弱友好', en: 'Colorblind Safe',
		light: ['#0072B2', '#009E73', '#E69F00', '#CC79A7'],
		dark: ['#56B4E9', '#34D3A8', '#F6B843', '#E48FB8']
	},
	{
		id: 'soft', zh: '低饱和柔和', en: 'Muted Soft',
		light: ['#5B6B8C', '#6E8F7E', '#B3986A', '#B07F84'],
		dark: ['#9FB0C8', '#A8C4B4', '#D6C29A', '#D4A7AB']
	}
];

var CUSTOM_KEYS = ['direct_down', 'proxy_down', 'direct_up', 'proxy_up'];
var IFACE_COLORS = [
	'#2563EB', '#0D9488', '#D97706', '#DB2777', '#7C3AED', '#059669',
	'#DC2626', '#0284C7', '#CA8A04', '#9333EA', '#0F766E', '#E11D48'
];
var IFACE_MAX = 32;

function isHexColor(v) { return typeof v === 'string' && HEX_RE.test(v); }
function normalizePalette(v) {
	var s = String(v == null ? '' : v).trim().toLowerCase();
	return ALL_PALETTES.indexOf(s) !== -1 ? s : 'default';
}
function parseMaybeJson(raw) {
	if (typeof raw === 'string') {
		try { return JSON.parse(raw); } catch (e) { return undefined; }
	}
	return raw;
}
function normalizeCustomPalette(raw) {
	var o = parseMaybeJson(raw);
	if (!o || typeof o !== 'object' || Array.isArray(o)) return null;
	var keys = Object.keys(o);
	if (keys.length !== CUSTOM_KEYS.length) return null;
	var out = {};
	for (var i = 0; i < CUSTOM_KEYS.length; i++) {
		var k = CUSTOM_KEYS[i];
		if (!isHexColor(o[k])) return null;
		out[k] = o[k];
	}
	return out;
}
function normalizeIfaceColors(raw) {
	var o = parseMaybeJson(raw);
	if (o === null || o === undefined) return null;
	if (typeof o !== 'object' || Array.isArray(o)) return null;
	var keys = Object.keys(o);
	if (keys.length > IFACE_MAX) return null;
	var out = {};
	for (var i = 0; i < keys.length; i++) {
		var k = String(keys[i] || '').trim();
		if (!k || k.length > 64 || !/^[A-Za-z0-9._:@\/-]+$/.test(k) || !isHexColor(o[keys[i]])) return null;
		out[k] = o[keys[i]];
	}
	return out;
}
function validateIfaceColors(raw) { return normalizeIfaceColors(raw) !== null; }
function validateCustomPalette(raw) { return normalizeCustomPalette(raw) !== null; }

function presetMeta(id) {
	var want = normalizePalette(id);
	for (var i = 0; i < PRESET_META.length; i++) if (PRESET_META[i].id === want) return PRESET_META[i];
	return PRESET_META[0];
}
function presetSwatches(id, isDark) {
	var m = presetMeta(id);
	return (isDark ? m.dark : m.light).slice();
}

function uniqSorted(list) {
	var seen = {}, out = [];
	(list || []).forEach(function(v) {
		var s = String(v == null ? '' : v).trim();
		if (s && !seen[s]) { seen[s] = true; out.push(s); }
	});
	return out.sort();
}
function classifyInterfaceName(name) {
	var s = String(name || '').trim().toLowerCase();
	if (!s) return '';
	if (/^(wan|pppoe|wwan|mwan|usb|sfp)/.test(s) || /(^|[._-])wan([0-9]+)?([._-]|$)/.test(s) || s.indexOf('pppoe') === 0) return 'wan';
	if (s.indexOf('.') !== -1 || /vlan/.test(s)) return 'lan';
	return 'lan';
}
function firstArray() {
	for (var i = 0; i < arguments.length; i++) if (Array.isArray(arguments[i])) return arguments[i];
	return null;
}
function firstString() {
	for (var i = 0; i < arguments.length; i++) {
		var v = arguments[i];
		if (typeof v === 'string' && v.trim()) return v.trim();
	}
	return '';
}
function classifyInterfaces(data) {
	data = data || {};
	var gw = (data.gateway && typeof data.gateway === 'object') ? data.gateway
		: ((data.health && data.health.gateway && typeof data.health.gateway === 'object') ? data.health.gateway : data);
	var wans = [], lans = [], vlans = [];

	var addWanList = function(list) { (list || []).forEach(function(v) { var s = String(v || '').trim(); if (s) wans.push(s); }); };
	var addLanList = function(list) { (list || []).forEach(function(v) { var s = String(v || '').trim(); if (s) { lans.push(s); if (s.indexOf('.') !== -1 || /vlan/i.test(s)) vlans.push(s); } }); };

	// Explicit multi-WAN / multi-LAN / VLAN arrays (preferred; allows future backend expansion).
	var wanArr = firstArray(gw.wans, data.wans, gw.wan_devs, data.wan_devs, gw.wan_interfaces, data.wan_interfaces);
	if (wanArr) addWanList(wanArr);
	var wanOne = firstString(gw.wan_dev, data.wan_dev, gw.wan_interface, data.wan_interface, wans.length ? '' : (gw.wan_phys || data.wan_phys));
	if (wanOne) wans.push(wanOne);

	var lanArr = firstArray(gw.lans, data.lans, gw.lan_devs, data.lan_devs, gw.lan_interfaces, data.lan_interfaces);
	if (lanArr) addLanList(lanArr);
	var lanOne = firstString(gw.lan_dev, data.lan_dev, gw.lan_interface, data.lan_interface, lans.length ? '' : (gw.lan_phys || data.lan_phys));
	if (lanOne) lans.push(lanOne);
	var vlanArr = firstArray(gw.vlans, data.vlans, gw.vlan_devs, data.vlan_devs, gw.vlan_interfaces, data.vlan_interfaces);
	if (vlanArr) addLanList(vlanArr);

	// Generic interface list (e.g. simulated multi-WAN + multi-VLAN input).
	var generic = firstArray(data.interfaces, data.ifaces, gw.interfaces, gw.ifaces);
	if (Array.isArray(data)) generic = data;
	if (generic) {
		generic.forEach(function(name) {
			var kind = classifyInterfaceName(name);
			if (kind === 'wan') wans.push(name);
			else if (kind === 'lan') addLanList([name]);
		});
	}
	wans = uniqSorted(wans);
	lans = uniqSorted(lans);
	vlans = uniqSorted(vlans);
	var all = uniqSorted(wans.concat(lans));
	return { wans: wans, lans: lans, vlans: vlans, all: all };
}
function shouldShowIfaceColors(wans, lans) {
	if (wans && !Array.isArray(wans) && typeof wans === 'object') {
		lans = wans.lans || wans.vlans || [];
		wans = wans.wans || [];
	}
	return (Array.isArray(wans) ? wans.length : 0) > 1 || (Array.isArray(lans) ? lans.length : 0) > 1;
}
function hashString(s) {
	var h = 2166136261 >>> 0;
	for (var i = 0; i < s.length; i++) { h ^= s.charCodeAt(i); h = Math.imul(h, 16777619) >>> 0; }
	return h >>> 0;
}
function ifaceColor(iface, allIfaces, overrides) {
	var name = String(iface || '').trim();
	if (!name) return IFACE_COLORS[0];
	if (overrides && typeof overrides === 'object' && isHexColor(overrides[name])) return overrides[name];
	var list = uniqSorted(Array.isArray(allIfaces) ? allIfaces : [name]);
	var idx = list.indexOf(name);
	if (idx < 0) idx = hashString(name) % IFACE_COLORS.length;
	return IFACE_COLORS[idx % IFACE_COLORS.length];
}
function buildIfaceColorMap(interfaces, overrides) {
	var list = uniqSorted(interfaces || []);
	var out = {};
	list.forEach(function(name) { out[name] = ifaceColor(name, list, overrides); });
	return out;
}

return baseclass.extend({
	PALETTE_IDS: PALETTE_IDS,
	ALL_PALETTES: ALL_PALETTES,
	PRESETS: PRESET_META,
	PRESET_META: PRESET_META,
	CUSTOM_KEYS: CUSTOM_KEYS,
	IFACE_COLORS: IFACE_COLORS,
	IFACE_MAX: IFACE_MAX,
	HEX_RE: HEX_RE,
	isHexColor: isHexColor,
	isValidHexColor: isHexColor,
	normalizePalette: normalizePalette,
	normalizeCustomPalette: normalizeCustomPalette,
	validateCustomPalette: validateCustomPalette,
	normalizeIfaceColors: normalizeIfaceColors,
	validateIfaceColors: validateIfaceColors,
	presetMeta: presetMeta,
	presetSwatches: presetSwatches,
	paletteColors: presetSwatches,
	classifyInterfaces: classifyInterfaces,
	detectInterfaces: classifyInterfaces,
	detectInterfaceGroups: classifyInterfaces,
	shouldShowIfaceColors: shouldShowIfaceColors,
	hashString: hashString,
	ifaceColor: ifaceColor,
	getIfaceColor: ifaceColor,
	ifaceColorMap: buildIfaceColorMap,
	buildIfaceColorMap: buildIfaceColorMap,
	buildIfaceColors: buildIfaceColorMap
});
