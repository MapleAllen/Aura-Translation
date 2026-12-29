export function aurora(canvas) {
  const w = innerWidth,
    h = innerHeight,
    ratio = devicePixelRatio
  canvas.width = w * ratio
  canvas.height = h * ratio
  const c = canvas.getContext('2d', { alpha: false })
  c.scale((w * ratio) / 1120, (h * ratio) / 410)
  const mobile = w < 600
  let seed = 182031
  const rand = () => (seed = (Math.imul(1664525, seed) + 1013904223) >>> 0) / 4294967296
  function gradient(x, y, u, v, stops) {
    const g = c.createLinearGradient(x, y, u, v)
    stops.forEach(([t, f]) => g.addColorStop(t, f))
    return g
  }
  function fill(fill, x = 0, y = 0, width = 1120, height = 410) {
    c.fillStyle = fill
    c.fillRect(x, y, width, height)
  }
  function glow(x, y, r, col) {
    let g = c.createRadialGradient(x, y, 0, x, y, r)
    g.addColorStop(0, col)
    g.addColorStop(1, 'transparent')
    fill(g)
  }
  fill(
    gradient(0, 0, 0, 372, [
      [0, '#051526'],
      [0.29, '#0b3544'],
      [0.58, '#155360'],
      [0.87, '#5abba9'],
      [1, '#98c8a1'],
    ]),
  )
  glow(692, 267, 399, '#91f5c780')
  glow(100, 40, 290, '#143a5355')
  glow(930, 52, 410, '#4054a755')
  for (let i = 0; i < 535; i++) {
    let x = rand() * 1120,
      y = rand() * 304,
      r = Math.pow(rand(), 5) * 1.2 + 0.19
    c.beginPath()
    c.fillStyle = 'rgba(190,246,245,' + (0.18 + rand() * 0.64) + ')'
    c.ellipse(x, y, r * (mobile ? 2 : 1), r, 0, 0, Math.PI * 2)
    c.fill()
  }
  for (const [x, y, s] of [
    [348, 53, 2.8],
    [538, 99, 4],
    [155, 46, 2],
    [1103, 204, 2.5],
    [29, 140, 2.3],
    [463, 275, 2.6],
    [1072, 33, 3],
  ]) {
    glow(x, y, 12, '#e1faff48')
    c.fillStyle = '#d6fffa'
    c.beginPath()
    c.moveTo(x - s * 0.84, y)
    c.lineTo(x - 0.55, y - 0.55)
    c.lineTo(x, y - s * 1.25)
    c.lineTo(x + 0.55, y - 0.55)
    c.lineTo(x + s * 0.84, y)
    c.lineTo(x + 0.55, y + 0.55)
    c.lineTo(x, y + s * 1.25)
    c.lineTo(x - 0.55, y + 0.55)
    c.fill()
  }
  c.globalCompositeOperation = 'screen'
  function curtain(fn, shift, color, base, top) {
    c.save()
    c.transform(1, 0, shift, 1, 0, 0)
    c.globalAlpha = base
    for (let x = -180; x < 1320; x += 0.67) {
      const y = fn(x),
        hh = top * (0.7 + 0.23 * Math.sin(x / 107) + 0.07 * Math.cos(x / 23)) * (0.8 + rand() * 0.34)
      const flicker = 0.73 + 0.09 * Math.sin(0.112 * x) + 0.09 * Math.cos(0.225 * x) + 0.13 * rand()
      c.globalAlpha = base * flicker
      const g = gradient(x, y - hh, x, y + 18, [
        [0, color + '00'],
        [0.28, color + '18'],
        [0.64, color + '70'],
        [0.9, color + 'b4'],
        [0.95, color + '83'],
        [1, color + '00'],
      ])
      fill(g, x, y - hh, 1.12, hh + 18)
    }
    c.restore()
  }
  curtain(
    (x) => 185 - 100 * Math.sin(x * 0.005 + 1.7) - 63 * Math.cos(x * 0.009 + 1.3),
    -0.2,
    '#388bff',
    0.18,
    241,
  )
  curtain(
    (x) => 45 + 0.025 * x + 54 * Math.sin(x * 0.009 + 4.6) + 35 * Math.sin(x * 0.013 + 0.55),
    -0.38,
    '#0e8575',
    0.42,
    148,
  )
  curtain(
    (x) => 204 + 68 * Math.cos(x * 0.013 + 1.4) + 38 * Math.sin(x * 0.018 + 2) - x * 0.18,
    -0.22,
    '#04c69e',
    0.56,
    220,
  )
  curtain(
    (x) => 0.95 * (204 + 68 * Math.cos(x * 0.013 + 1.4) + 38 * Math.sin(x * 0.018 + 2) - x * 0.18) + 3,
    -0.22,
    '#54dda4',
    0.33,
    85,
  )
  curtain((x) => 252 + 66 * Math.sin(x * 0.012 + 1) - x * 0.135, -0.15, '#1ac69a', 0.36, 155)
  c.globalCompositeOperation = 'source-over'
  fill(
    gradient(30, 0, 706, 0, [
      [0, '#051928e8'],
      [0.34, '#061d2bcd'],
      [0.62, '#072331a7'],
      [1, '#08283500'],
    ]),
  )
  function ridge(
    coords,
    paint,
    spread = 2,
    bank = [
      [1121, 410],
      [-1, 410],
    ],
  ) {
    let pts = []
    function seg(x, y, x2, y2, n) {
      if (x2 - x <= 2) {
        pts.push([x, y])
        return
      }
      const mx = x + (x2 - x) * (0.33 + rand() * 0.34)
      const my = y + ((y2 - y) * (mx - x)) / (x2 - x) + (rand() - 0.5) * n
      seg(x, y, mx, my, n * 0.66)
      seg(mx, my, x2, y2, n * 0.66)
    }
    for (let i = 1; i < coords.length; i++) {
      let a = coords[i - 1],
        b = coords[i]
      seg(...a, ...b, spread)
    }
    pts.push(coords.at(-1))
    c.beginPath()
    c.moveTo(...pts[0])
    for (const p of pts) c.lineTo(...p)
    for (const p of bank) c.lineTo(...p)
    c.closePath()
    c.fillStyle = paint
    c.fill()
    return pts
  }
  const far = gradient(0, 256, 0, 354, [
    [0, '#41858a'],
    [1, '#336173'],
  ])
  ridge(
    [
      [0, 280],
      [72, 298],
      [137, 275],
      [175, 300],
      [258, 313],
      [330, 290],
      [355, 298],
      [421, 265],
      [441, 284],
      [463, 280],
      [506, 302],
      [577, 262],
      [606, 275],
      [673, 255],
      [757, 311],
      [862, 287],
      [966, 288],
      [1056, 242],
      [1120, 269],
    ],
    far,
    9,
  )
  const pts = ridge(
    [
      [0, 264],
      [68, 312],
      [132, 296],
      [160, 304],
      [244, 332],
      [309, 314],
      [349, 324],
      [387, 310],
      [441, 326],
      [473, 317],
      [503, 294],
      [524, 298],
      [561, 274],
      [584, 291],
      [626, 307],
      [670, 295],
      [755, 308],
      [762, 313],
      [874, 302],
      [898, 293],
      [977, 306],
      [1057, 264],
      [1120, 239],
    ],
    gradient(0, 260, 0, 350, [
      [0, '#183f53'],
      [1, '#204656'],
    ]),
    10,
  )
  for (const [x, y] of pts) {
    if (rand() < 0.64 && y < 313) {
      let o = Math.max(0, Math.min(1, (315 - y) / 42)) * 0.44 * rand()
      c.fillStyle = 'rgba(168,228,207,' + o + ')'
      let dy = rand() * 20 + 1
      c.beginPath()
      c.moveTo(x, y)
      c.lineTo(x + 1.3, y + 0.5)
      c.lineTo(x + dy * 1.1, y + dy * 0.95)
      c.fill()
    }
  }
  const teal = gradient(0, 336, 0, 410, [
    [0, '#2f6971'],
    [0.1, '#418588'],
    [1, '#103849'],
  ])
  fill(teal, 0, 342, 1120, 80)
  glow(507, 349, 218, '#82dfca44')
  for (let i = 0; i < 490; i++) {
    let y = 342 + 68 * rand(),
      x = rand() * 1120
    c.fillStyle = rand() < 0.4 ? '#b4e6d84a' : '#102e4250'
    c.fillRect(x, y, 2 + rand() * 41, rand() * 0.95)
  }
  function tree(x, y, h, col) {
    c.fillStyle = col
    c.fillRect(x - h * 0.009, y - h, h * 0.018, h)
    for (let k = 1; k < 13; k++) {
      let yy = y - h + h * (0.06 * k),
        b = h * (0.013 + 0.011 * k) * (mobile ? 1.9 : 1),
        hang = h * (0.12 + rand() * 0.066)
      c.beginPath()
      c.moveTo(x, yy - h * 0.087)
      c.lineTo(x - b * (0.7 + rand() * 0.3), yy + hang)
      c.lineTo(x, yy + hang * 0.52)
      c.lineTo(x + b * (0.7 + rand() * 0.3), yy + hang)
      c.closePath()
      c.fill()
    }
  }
  function shore(coords, col, peak, bank) {
    const points = ridge(coords, col, 3, bank)
    for (let i = 0; i < points.length; i++) {
      const [x, y] = points[i]
      const edge = bank ? Math.min(1, (x - coords[0][0]) / 72, (coords.at(-1)[0] - x) / 72) : 1
      if (y < 408 && rand() > 0.19)
        tree(x, y + 1, peak * (0.08 + Math.pow(rand(), 1.6)) * (0.65 + 0.4 * Math.cos(x / 36)) * edge, col)
    }
  }
  // Each spit ends at the waterline. Trace its lower edge back towards the
  // foreground instead of dropping a vertical edge to the bottom of the canvas.
  const left = mobile ? 385 : 438,
    right = mobile ? 686 : 624
  shore(
    [
      [0, 296],
      [70, 315],
      [202, 338],
      [280, 341],
      [left - 55, 350],
      [left, 354],
    ],
    '#123745',
    18,
    [
      [left - 42, 355],
      [left - 35, 356],
      [left - 98, 357],
      [220, 362],
      [0, 380],
    ],
  )
  shore(
    [
      [right, 350],
      [right + 58, 346],
      [805, 335],
      [954, 327],
      [1120, 299],
    ],
    '#123745',
    17,
    [
      [1120, 385],
      [914, 364],
      [807, 357],
      [right + 87, 354],
      [right + 106, 353],
      [right + 36, 352],
    ],
  )
  shore(
    [
      [0, 337],
      [96, 345],
      [179, 361],
      [263, 362],
      [321, 370],
    ],
    '#0b2936',
    36,
    [
      [274, 372],
      [286, 373],
      [197, 377],
      [105, 389],
      [0, 402],
    ],
  )
  shore(
    [
      [734, 370],
      [809, 355],
      [863, 351],
      [944, 347],
      [1018, 329],
      [1120, 325],
    ],
    '#0b2936',
    38,
    [
      [1120, 397],
      [961, 387],
      [884, 377],
      [811, 374],
      [827, 373],
    ],
  )
  shore(
    [
      [0, 355],
      [68, 369],
      [133, 384],
      [198, 393],
      [253, 394],
      [356, 413],
      [659, 416],
      [769, 398],
      [827, 387],
      [977, 375],
      [1030, 366],
      [1120, 346],
    ],
    '#061b26',
    58,
  )
  for (let i = 0; i < 44; i++) {
    let x = rand() * 172
    tree(x, 411, Math.pow(rand(), 1.1) * 106 * (1 - x / 190) + 31, '#041721')
  }
  for (let i = 0; i < 50; i++) {
    let x = rand() * 139
    tree(1120 - x, 411, Math.pow(rand(), 1.38) * 116 * (1 - x / 149) + 49, '#041721')
  }
  if (mobile)
    fill(
      gradient(0, 0, 0, 350, [
        [0, '#0b1e3366'],
        [1, '#04202a11'],
      ]),
    )
}
