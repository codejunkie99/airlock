// Keep checkout navigation native. The hosted form supports wallet payments and
// autofill, and an unavailable frame never delays a buyer or creates an extra session.
for (const link of document.querySelectorAll('[data-checkout]')) {
  link.addEventListener('click', event => {
    if (event.button === 0 && !event.defaultPrevented) {
      window.tokenmaxxTrack?.('Buy clicked', { placement: link.dataset.checkout });
    }
  });
}
