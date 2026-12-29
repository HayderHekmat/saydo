/* Saydo public website — progressive enhancements (zero external deps, zero cookies/trackers). */
(function () {
	var root = document.documentElement;

	/* ---------- Theme toggle (light / dark) ---------- */
	var themeBtns = document.querySelectorAll('[data-theme-toggle]');
	var setTheme = function (theme, persist) {
		root.setAttribute('data-theme', theme);
		var label = theme === 'dark' ? 'Switch to light theme' : 'Switch to dark theme';
		themeBtns.forEach(function (btn) {
			btn.setAttribute('aria-label', label);
			btn.setAttribute('aria-pressed', theme === 'dark' ? 'true' : 'false');
		});
		if (persist) {
			try {
				window.localStorage.setItem('saydo-theme', theme);
			} catch (_) {}
		}
	};

	if (themeBtns.length) {
		var current = root.getAttribute('data-theme') || (window.matchMedia && window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light');
		setTheme(current, false);
		themeBtns.forEach(function (btn) {
			btn.addEventListener('click', function () {
				var next = root.getAttribute('data-theme') === 'dark' ? 'light' : 'dark';
				setTheme(next, true);
			});
		});
	}

	/* ---------- Hero product showcase tabs ---------- */
	var showcase = document.querySelector('[data-showcase]');
	if (showcase) {
		var sTabs = Array.prototype.slice.call(showcase.querySelectorAll('[role="tab"]'));
		var sPanels = Array.prototype.slice.call(showcase.querySelectorAll('[role="tabpanel"]'));
		var activateShowcase = function (id, focusTab) {
			sTabs.forEach(function (t) {
				var on = t.getAttribute('aria-controls') === id;
				t.setAttribute('aria-selected', on ? 'true' : 'false');
				t.tabIndex = on ? 0 : -1;
				if (on && focusTab) t.focus();
			});
			sPanels.forEach(function (p) {
				p.hidden = p.id !== id;
			});
		};
		sTabs.forEach(function (tab, idx) {
			tab.addEventListener('click', function () {
				activateShowcase(tab.getAttribute('aria-controls'), false);
			});
			tab.addEventListener('keydown', function (e) {
				var next = -1;
				if (e.key === 'ArrowRight') next = (idx + 1) % sTabs.length;
				else if (e.key === 'ArrowLeft') next = (idx - 1 + sTabs.length) % sTabs.length;
				else if (e.key === 'Home') next = 0;
				else if (e.key === 'End') next = sTabs.length - 1;
				if (next >= 0) {
					e.preventDefault();
					activateShowcase(sTabs[next].getAttribute('aria-controls'), true);
				}
			});
		});
	}

	/* ---------- OS install tabs (synced across groups) ---------- */
	var groups = document.querySelectorAll('.os-tabs[data-os-group]');
	if (groups.length) {
		var setOs = function (os) {
			groups.forEach(function (group) {
				group.querySelectorAll('.os-tab').forEach(function (tab) {
					var active = tab.getAttribute('data-os') === os;
					tab.setAttribute('aria-selected', active ? 'true' : 'false');
					tab.tabIndex = active ? 0 : -1;
				});
				group.querySelectorAll('.os-panel').forEach(function (panel) {
					panel.hidden = panel.getAttribute('data-os') !== os;
				});
			});
		};
		groups.forEach(function (group) {
			group.classList.add('is-ready');
			var tabs = Array.prototype.slice.call(group.querySelectorAll('.os-tab'));
			tabs.forEach(function (tab, idx) {
				tab.addEventListener('click', function () {
					setOs(tab.getAttribute('data-os'));
				});
				tab.addEventListener('keydown', function (e) {
					var nextIdx = -1;
					if (e.key === 'ArrowRight') nextIdx = (idx + 1) % tabs.length;
					else if (e.key === 'ArrowLeft') nextIdx = (idx - 1 + tabs.length) % tabs.length;
					else if (e.key === 'Home') nextIdx = 0;
					else if (e.key === 'End') nextIdx = tabs.length - 1;
					if (nextIdx >= 0) {
						e.preventDefault();
						setOs(tabs[nextIdx].getAttribute('data-os'));
						tabs[nextIdx].focus();
					}
				});
			});
		});
		setOs('windows');
	}

	/* ---------- Copy buttons (code blocks & hero install bar) ---------- */
	var copyBtns = document.querySelectorAll('.code-block .copy-btn, [data-copy-target]');
	if (!copyBtns.length) return;

	var live = document.createElement('div');
	live.className = 'sr-only';
	live.setAttribute('role', 'status');
	live.setAttribute('aria-live', 'polite');
	live.setAttribute('aria-atomic', 'true');
	document.body.appendChild(live);

	var announce = function (msg) {
		live.textContent = '';
		window.setTimeout(function () {
			live.textContent = msg;
		}, 20);
	};

	var fallbackCopy = function (text) {
		return new Promise(function (resolve, reject) {
			var ta = document.createElement('textarea');
			ta.value = text;
			ta.setAttribute('readonly', '');
			ta.style.position = 'fixed';
			ta.style.opacity = '0';
			document.body.appendChild(ta);
			ta.select();
			try {
				if (document.execCommand('copy')) resolve();
				else reject(new Error('Copy command failed'));
			} catch (err) {
				reject(err);
			} finally {
				document.body.removeChild(ta);
			}
		});
	};

	copyBtns.forEach(function (btn) {
		btn.addEventListener('click', function () {
			var targetSel = btn.getAttribute('data-copy-target');
			var code = targetSel ? document.querySelector(targetSel) : btn.parentElement.querySelector('code');
			if (!code) return;
			var orig = btn.getAttribute('data-label') || btn.textContent;
			var text = code.textContent.trim();
			var show = function (label, ok, announcement) {
				btn.textContent = label;
				btn.classList.toggle('is-copied', ok);
				announce(announcement);
				window.setTimeout(function () {
					btn.textContent = orig;
					btn.classList.remove('is-copied');
				}, 1800);
			};
			var p = navigator.clipboard && window.isSecureContext
				? navigator.clipboard.writeText(text).catch(function () { return fallbackCopy(text); })
				: fallbackCopy(text);
			p.then(
				function () { show('Copied', true, 'Copied to clipboard.'); },
				function () { show('Failed', false, 'Could not copy automatically. Select and copy manually.'); }
			);
		});
	});
})();
