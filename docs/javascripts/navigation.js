// SPDX-License-Identifier: Apache-2.0
// Material's drawer uses a label and a hidden checkbox. Give the opener
// native keyboard behavior while keeping the theme's drawer and overlay.
(() => {
  const toggle = document.getElementById('__drawer');
  const label = document.querySelector('.md-header label[for="__drawer"]');
  const drawer = document.querySelector('.md-sidebar--primary');
  if (!toggle || !label || !drawer) return;
  const button = document.createElement('button');
  button.type = 'button';
  button.className = label.className + ' eda-menu';
  button.setAttribute('aria-label', 'Navigation menu');
  drawer.id ||= 'eda-navigation';
  button.setAttribute('aria-controls', drawer.id);
  button.append(...label.childNodes);
  label.replaceWith(button);
  button.addEventListener('click', () => toggle.click());
  const update = () => button.setAttribute('aria-expanded', String(toggle.checked));
  update();
  toggle.addEventListener('change', () => {
    update();
    if (toggle.checked) {
      drawer.querySelector('a.md-nav__link--active, a.md-nav__link')?.focus();
    } else if (drawer.contains(document.activeElement)) {
      button.focus();
    }
  });
  document.addEventListener('keydown', event => {
    if (event.key === 'Escape' && toggle.checked) {
      toggle.click();
      button.focus();
    }
  }, true);
})();
