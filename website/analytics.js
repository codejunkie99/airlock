window.va = window.va || function () {
  (window.vaq = window.vaq || []).push(arguments);
};

// Checkout URLs can contain a session identifier. Only send the public path.
window.va('beforeSend', event => {
  const url = new URL(event.url, location.origin);
  url.search = '';
  url.hash = '';
  return { ...event, url: url.href };
});

window.tokenmaxxTrack = (name, data) => {
  try {
    window.va('event', { name, data });
  } catch {}
};
