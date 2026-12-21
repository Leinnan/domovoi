/**
 * Lightweight, accessible landing-page interactions:
 * - WAI-ARIA tab switching (click + ArrowLeft/ArrowRight/Home/End)
 * - Copy-to-clipboard button feedback
 * - OS detection for hero CTA and download tab pre-selection
 */

function detectOs(): 'macos' | 'windows' | 'linux' | 'ios' | 'android' | '' {
  const ua = navigator.userAgent || '';
  if (/iPhone|iPad|iPod/i.test(ua)) return 'ios';
  if (/Android/i.test(ua)) return 'android';
  if (/Mac OS X|Macintosh/i.test(ua)) return 'macos';
  if (/Windows/i.test(ua)) return 'windows';
  if (/Linux/i.test(ua)) return 'linux';
  return '';
}

const OS_LABELS: Record<string, string> = {
  macos: 'macOS',
  windows: 'Windows',
  linux: 'Linux',
  ios: 'iOS / iPadOS',
  android: 'Android',
};

function initTabs(): void {
  document.querySelectorAll<HTMLElement>('[data-tabs]').forEach((root) => {
    const tabs = Array.from(root.querySelectorAll<HTMLButtonElement>('[role="tab"]'));
    const panels = Array.from(root.querySelectorAll<HTMLElement>('[role="tabpanel"]'));
    if (tabs.length === 0) return;

    const activate = (targetTab: HTMLButtonElement): void => {
      const targetId = targetTab.getAttribute('aria-controls');
      tabs.forEach((tab) => {
        const active = tab === targetTab;
        tab.setAttribute('aria-selected', active ? 'true' : 'false');
        tab.tabIndex = active ? 0 : -1;
      });
      panels.forEach((panel) => {
        panel.hidden = panel.id !== targetId;
      });
    };

    tabs.forEach((tab) => {
      tab.tabIndex = tab.getAttribute('aria-selected') === 'true' ? 0 : -1;
      tab.addEventListener('click', () => activate(tab));
    });

    const tablist = root.querySelector<HTMLElement>('[role="tablist"]');
    tablist?.addEventListener('keydown', (e) => {
      const current = tabs.indexOf(document.activeElement as HTMLButtonElement);
      if (current === -1) return;
      let next = -1;
      if (e.key === 'ArrowRight') next = (current + 1) % tabs.length;
      else if (e.key === 'ArrowLeft') next = (current - 1 + tabs.length) % tabs.length;
      else if (e.key === 'Home') next = 0;
      else if (e.key === 'End') next = tabs.length - 1;
      if (next !== -1) {
        e.preventDefault();
        activate(tabs[next]);
        tabs[next].focus();
      }
    });

    // Optional OS auto-selection for the download widget
    if (root.hasAttribute('data-os-tabs')) {
      const os = detectOs();
      const match = tabs.find((t) => t.dataset.os === os);
      if (match) activate(match);
    }
  });
}

function initHeroOsLabel(): void {
  const label = document.querySelector<HTMLElement>('[data-hero-os-label]');
  if (!label) return;
  const os = detectOs();
  if (os && OS_LABELS[os]) {
    label.textContent = `Download for ${OS_LABELS[os]}`;
  }
}

function initCopyButtons(): void {
  document.querySelectorAll<HTMLButtonElement>('[data-copy]').forEach((btn) => {
    btn.addEventListener('click', async () => {
      const text = btn.getAttribute('data-copy') || '';
      try {
        await navigator.clipboard.writeText(text);
        const prev = btn.textContent;
        btn.textContent = 'Copied';
        btn.classList.add('is-copied');
        window.setTimeout(() => {
          btn.textContent = prev;
          btn.classList.remove('is-copied');
        }, 1500);
      } catch {
        // Clipboard unavailable
      }
    });
  });
}

initTabs();
initHeroOsLabel();
initCopyButtons();
