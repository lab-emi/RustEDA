// SPDX-License-Identifier: Apache-2.0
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
