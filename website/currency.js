// Show ₹400 before first paint for India Standard Time, then let /api/geo win.
// ?currency=INR or ?currency=USD stays put so either price can be checked by hand.
(function () {
  var query = ''
  try { query = (new URLSearchParams(location.search).get('currency') || '').toUpperCase() } catch (e) {}
  var locked = query === 'INR' || query === 'USD'
  function fromZone() {
    try {
      var tz = Intl.DateTimeFormat().resolvedOptions().timeZone
      if (tz === 'Asia/Kolkata' || tz === 'Asia/Calcutta') return 'INR'
    } catch (e) {}
    return 'USD'
  }
  function apply(currency) {
    var inr = currency === 'INR'
    document.documentElement.dataset.currency = inr ? 'INR' : 'USD'
    document.querySelectorAll('meta[data-price-usd]').forEach(function (node) {
      var next = node.getAttribute(inr ? 'data-price-inr' : 'data-price-usd')
      if (next != null) node.setAttribute('content', next)
    })
    var ld = document.querySelector('script[type="application/ld+json"]')
    if (!ld) return
    try {
      var data = JSON.parse(ld.textContent)
      if (!data.offers) return
      data.offers.price = inr ? '400' : '3.99'
      data.offers.priceCurrency = inr ? 'INR' : 'USD'
      ld.textContent = JSON.stringify(data)
    } catch (e) {}
  }
  apply(locked ? query : fromZone())
  if (locked || typeof fetch !== 'function') return
  fetch('/api/geo', { headers: { accept: 'application/json' } })
    .then(function (res) { return res && res.ok ? res.json() : null })
    .then(function (data) {
      if (!data || typeof data.country !== 'string' || !data.country) return
      apply(data.country.toUpperCase() === 'IN' ? 'INR' : 'USD')
    })
    .catch(function () {})
})()
