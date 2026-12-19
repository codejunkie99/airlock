let checkoutOpen = false;
// WebKit blocked the embedded form in our checkout test. Mobile buyers also benefit
// from the full-page wallet and address autofill experience. Embed on desktop Chromium.
const desktopChromium = /(?:Chrome|Chromium|Edg)\//.test(navigator.userAgent) &&
  !/Mobile|Android|iPhone|iPad|iPod/.test(navigator.userAgent);

for (const link of document.querySelectorAll('[data-checkout]')) {
  link.addEventListener('click', async event => {
    if (event.button !== 0 || event.defaultPrevented) return;
    const embed = window.Polar?.EmbedCheckout;
    const modified = event.metaKey || event.ctrlKey || event.shiftKey || event.altKey;
    const embedded = Boolean(embed) && !modified && desktopChromium;
    if (embedded && checkoutOpen) {
      event.preventDefault();
      return;
    }

    const placement = link.dataset.checkout;
    window.tokenmaxxTrack?.('Buy clicked', { placement, mode: embedded ? 'embedded' : 'hosted' });
    // Keep the direct checkout link working with blocked scripts and new-tab clicks.
    if (!embedded) return;

    event.preventDefault();
    checkoutOpen = true;
    const fallback = () => {
      window.tokenmaxxTrack?.('Checkout fallback', { placement });
      location.assign(link.href);
    };
    const timeout = setTimeout(fallback, 6000);
    try {
      const checkout = await embed.create(link.href, 'light');
      clearTimeout(timeout);
      window.tokenmaxxTrack?.('Checkout opened', { placement });
      checkout.addEventListener('confirmed', () => {
        window.tokenmaxxTrack?.('Payment submitted', { placement });
      }, { once: true });
      checkout.addEventListener('close', () => {
        checkoutOpen = false;
        window.tokenmaxxTrack?.('Checkout closed', { placement });
        link.focus({ preventScroll: true });
      }, { once: true });
    } catch {
      clearTimeout(timeout);
      fallback();
    }
  });
}
