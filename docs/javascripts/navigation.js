// SPDX-License-Identifier: Apache-2.0
// Only wide tables need an extra Tab stop. Observe the content and its
// viewport so this also responds to changes in zoom, fonts and navigation.
window.addEventListener('load', () => {
  // Keep the addressable line IDs without tabbing through empty self-links.
  for (const anchor of document.querySelectorAll('pre code a[id^="__codelineno-"]:empty')) {
    if (anchor.getAttribute('href') === '#' + anchor.id) anchor.removeAttribute('href');
  }
  for (const viewport of document.querySelectorAll('article .md-typeset__table')) {
    const table = viewport.querySelector('table');
    if (!table) continue;
    const headers = [...table.querySelectorAll('thead th')].map(th => th.innerText).join(', ');
    const observer = new ResizeObserver(() => {
      if (viewport.scrollWidth > viewport.clientWidth + 1) {
        viewport.tabIndex = 0;
        viewport.setAttribute('role', 'group');
        viewport.setAttribute('aria-label', 'Scrollable table. ' + headers);
      } else {
        for (const attr of ['tabindex', 'role', 'aria-label']) viewport.removeAttribute(attr);
      }
    });
    observer.observe(table);
    observer.observe(viewport);
  }
});

// Material listens for key releases. Pasting from a menu, dictating a
// query or accepting a mobile suggestion can produce only an input event.
(() => {
  const box = document.querySelector('[data-md-component="search-query"]');
  const status = document.querySelector('.md-search-result__meta');
  if (!box || !status) return;
  const loading = status.textContent.trim();
  let starting = loading === 'Initializing search';
  let pending = false;
  function notify() {
    if (starting || !pending) return;
    pending = false;
    box.dispatchEvent(new KeyboardEvent('keyup', { bubbles: true }));
  }
  box.addEventListener('input', event => {
    pending = !event.isComposing;
    if (pending && !starting) requestAnimationFrame(notify);
  });
  box.addEventListener('keyup', () => { if (!starting) pending = false; });

  if (!starting) return;
  const placeholder = box.placeholder;
  box.placeholder = loading;
  box.setAttribute('aria-busy', 'true');
  const observer = new MutationObserver(() => {
    if (status.textContent.trim() === loading) return;
    observer.disconnect();
    box.placeholder = placeholder;
    box.removeAttribute('aria-busy');
    starting = false;
    requestAnimationFrame(notify);
  });
  observer.observe(status, { childList: true, characterData: true, subtree: true });
})();

// Material has a label. Zensical already provides a keyboard button.
// Both should move focus into the open navigation and return it on close.
(() => {
  const toggle = document.getElementById('__drawer');
  const label = document.querySelector('.md-header label[for="__drawer"]');
  const native = document.querySelector('.md-header button[data-md-component="drawer"]');
  const drawer = document.querySelector('.md-sidebar--primary');
  if (!toggle || (!label && !native) || !drawer) return;
  const button = native || document.createElement('button');
  if (!native) {
    button.type = 'button';
    button.className = label.className;
    drawer.id ||= 'eda-navigation';
    button.setAttribute('aria-controls', drawer.id);
    button.append(...label.childNodes);
    label.replaceWith(button);
    button.addEventListener('click', () => toggle.click());
  }
  button.classList.add('eda-menu');
  button.setAttribute('aria-label', 'Navigation menu');
  function moveFocus(open) {
    if (open) {
      const links = [...drawer.querySelectorAll('a.md-nav__link')].filter(a => a.offsetWidth);
      (links.find(a => a.classList.contains('md-nav__link--active')) || links[0])?.focus();
    } else if (drawer.contains(document.activeElement)) {
      button.focus();
    }
  }
  if (native) {
    const observer = new MutationObserver(() => moveFocus(button.getAttribute('aria-expanded') === 'true'));
    observer.observe(button, { attributes: true, attributeFilter: ['aria-expanded'] });
    return;
  }
  button.setAttribute('aria-expanded', String(toggle.checked));
  toggle.addEventListener('change', () => {
    button.setAttribute('aria-expanded', String(toggle.checked));
    moveFocus(toggle.checked);
  });
  document.addEventListener('keydown', event => {
    if (event.key === 'Escape' && toggle.checked) {
      toggle.click();
      button.focus();
    }
  }, true);
})();
