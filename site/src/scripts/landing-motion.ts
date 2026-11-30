/**
 * Landing-page motion orchestration:
 * - Progressive-enhancement scroll reveals (visible without JS or with reduced motion)
 * - Subtle pointer-tracked brass specular sheen on [data-spotlight] surfaces
 * - Gliding pill indicators for .segmented[role="tablist"] controls
 */

function initLandingMotion(): void {
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const finePointer = window.matchMedia('(hover: hover) and (pointer: fine)').matches;

  initSlidingTabs(reducedMotion);

  if (finePointer) {
    initCardSpotlights();
  }

  if (!reducedMotion) {
    initScrollReveals();
  }
}

function initScrollReveals(): void {
  const revealNodes = Array.from(document.querySelectorAll<HTMLElement>('[data-reveal]'));
  if (revealNodes.length === 0) return;

  // Assign subtle stagger offsets inside [data-reveal-group] containers
  document.querySelectorAll<HTMLElement>('[data-reveal-group]').forEach((group) => {
    const items = Array.from(group.querySelectorAll<HTMLElement>('[data-reveal]'));
    items.forEach((item, index) => {
      if (!item.style.getPropertyValue('--reveal-delay')) {
        item.style.setProperty('--reveal-delay', `${Math.min(index * 55, 275)}ms`);
      }
    });
  });

  document.documentElement.classList.add('has-motion');

  if (!('IntersectionObserver' in window)) {
    revealNodes.forEach((el) => el.classList.add('is-revealed'));
    return;
  }

  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (entry.isIntersecting) {
          entry.target.classList.add('is-revealed');
          observer.unobserve(entry.target);
        }
      }
    },
    { threshold: 0.08, rootMargin: '0px 0px -36px 0px' },
  );

  for (const el of revealNodes) {
    const rect = el.getBoundingClientRect();
    if (rect.top < window.innerHeight * 0.92) {
      el.classList.add('is-revealed');
    } else {
      observer.observe(el);
    }
  }
}

function initCardSpotlights(): void {
  const surfaces = Array.from(document.querySelectorAll<HTMLElement>('[data-spotlight]'));
  if (surfaces.length === 0) return;

  let activeSurface: HTMLElement | null = null;
  let pendingX = 0;
  let pendingY = 0;
  let rafId: number | null = null;

  const flush = (): void => {
    rafId = null;
    if (!activeSurface) return;
    const rect = activeSurface.getBoundingClientRect();
    activeSurface.style.setProperty('--mx', `${(pendingX - rect.left).toFixed(1)}px`);
    activeSurface.style.setProperty('--my', `${(pendingY - rect.top).toFixed(1)}px`);
  };

  for (const el of surfaces) {
    el.addEventListener(
      'pointermove',
      (e) => {
        activeSurface = el;
        pendingX = e.clientX;
        pendingY = e.clientY;
        if (rafId === null) {
          rafId = requestAnimationFrame(flush);
        }
      },
      { passive: true },
    );
  }
}

function initSlidingTabs(reducedMotion: boolean): void {
  const tablists = Array.from(document.querySelectorAll<HTMLElement>('.segmented[role="tablist"]'));

  for (const list of tablists) {
    const tabs = Array.from(list.querySelectorAll<HTMLElement>('[role="tab"]'));
    if (tabs.length < 2) continue;

    const indicator = document.createElement('span');
    indicator.className = 'segmented-indicator';
    indicator.setAttribute('aria-hidden', 'true');
    if (reducedMotion) {
      indicator.style.transition = 'none';
    }
    list.prepend(indicator);

    const sync = (instant = false): void => {
      const active =
        tabs.find((t) => t.getAttribute('aria-selected') === 'true' || t.classList.contains('is-active')) ||
        tabs[0];
      if (!active) return;

      const x = active.offsetLeft;
      const y = active.offsetTop;
      const w = active.offsetWidth;
      const h = active.offsetHeight;
      if (w === 0 || h === 0) return;

      if (instant || reducedMotion) {
        const prev = indicator.style.transition;
        indicator.style.transition = 'none';
        indicator.style.width = `${w}px`;
        indicator.style.height = `${h}px`;
        indicator.style.transform = `translate3d(${x}px, ${y}px, 0)`;
        void indicator.offsetWidth;
        indicator.style.transition = prev;
      } else {
        indicator.style.width = `${w}px`;
        indicator.style.height = `${h}px`;
        indicator.style.transform = `translate3d(${x}px, ${y}px, 0)`;
      }

      list.classList.add('has-indicator');
    };

    sync(true);

    // Watch aria-selected mutations so clicks, keyboard arrows, and OS auto-detect stay synced
    const attrObserver = new MutationObserver(() => sync(false));
    for (const tab of tabs) {
      attrObserver.observe(tab, { attributes: true, attributeFilter: ['aria-selected', 'class'] });
    }

    if (typeof ResizeObserver !== 'undefined') {
      const ro = new ResizeObserver(() => sync(true));
      ro.observe(list);
    } else {
      window.addEventListener('resize', () => sync(true), { passive: true });
    }
  }
}

initLandingMotion();
