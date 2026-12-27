/* Shared progressive enhancements for Saydo static docs site (no external deps). */
(function () {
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

	var buttons = document.querySelectorAll('.code-block .copy-btn');
	if (!buttons.length) return;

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

	buttons.forEach(function (btn) {
		btn.addEventListener('click', function () {
			var code = btn.parentElement.querySelector('code');
			if (!code) return;
			var text = code.textContent;
			var show = function (label, ok, announcement) {
				btn.textContent = label;
				btn.classList.toggle('is-copied', ok);
				announce(announcement);
				window.setTimeout(function () {
					btn.textContent = 'Copy';
					btn.classList.remove('is-copied');
				}, 1800);
			};
			var p = navigator.clipboard && window.isSecureContext
				? navigator.clipboard.writeText(text).catch(function () { return fallbackCopy(text); })
				: fallbackCopy(text);
			p.then(
				function () { show('Copied', true, 'Copied to clipboard.'); },
				function () { show('Copy failed', false, 'Could not copy automatically. Select the command and copy it manually.'); }
			);
		});
	});
})();
