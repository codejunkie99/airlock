// Show the rupee price before first paint for India Standard Time, then let /api/geo win.
// No URL override: the visitor's location alone picks the price, so ?currency=USD can't show Indian visitors the dollar price.
(function () {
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
      // app.js keeps these attributes on the live price, so a later geo answer can't put the launch price back.
      data.offers.price = ld.getAttribute(inr ? 'data-price-inr' : 'data-price-usd') || data.offers.price
      data.offers.priceCurrency = inr ? 'INR' : 'USD'
      ld.textContent = JSON.stringify(data)
    } catch (e) {}
  }
  apply(fromZone())
  if (typeof fetch !== 'function') return
  fetch('/api/geo', { headers: { accept: 'application/json' } })
    .then(function (res) { return res && res.ok ? res.json() : null })
    .then(function (data) {
      if (!data || typeof data.country !== 'string' || !data.country) return
      apply(data.country.toUpperCase() === 'IN' ? 'INR' : 'USD')
    })
    .catch(function () {})
})()
