// Draws the button icons and saves them as PNG (base64) in src/icons.js.
// Run with: npm run icons   (only needed after changing an icon here)
//
// Each icon is drawn on a 24 x 24 grid in white, so it shows on any
// button colour, with a clear background.

const fs = require('node:fs')
const path = require('node:path')
const { Resvg } = require('@resvg/resvg-js')

// Size the icons are drawn at, in pixels. Companion always scales a preset's
// picture to fit the button, so this sets sharpness, not size: big enough
// to stay crisp on large buttons and in the web buttons page.
const ICON_SIZE = 192
// How see-through the icons are: 1 is solid, 0.3 is faint so the text over them stays easy to read.
const ICON_OPACITY = 0.3
// Built-in icons are drawn on a 24 x 24 grid. This adds space round them, so
// they fill about two thirds of the button.
const ICON_VIEWBOX = '-6 -6 36 36'

// Bold, rounded style. LINE for thick strokes, THIN for details,
// SOLID for filled shapes with rounded corners.
const line = (width = 3.2) =>
	`fill="none" stroke="#fff" stroke-width="${width}" stroke-linecap="round" stroke-linejoin="round"`
const LINE = line()
const THIN = line(2.2)
const SOLID = 'fill="#fff" stroke="#fff" stroke-width="2" stroke-linejoin="round"'
const FILL = 'fill="#fff"'
/** Cuts the given shapes (drawn in black) out of what is inside it. */
const cutOut = (id, cut, body) =>
	`<mask id="${id}"><rect x="-6" y="-6" width="36" height="36" fill="#fff"/>${cut}</mask><g mask="url(#${id})">${body}</g>`

const icons = {
	play: `<path ${SOLID} d="M7 5l12 7-12 7z"/>`,
	pause: `<rect ${FILL} x="5.5" y="4.5" width="4.5" height="15" rx="1.4"/><rect ${FILL} x="14" y="4.5" width="4.5" height="15" rx="1.4"/>`,
	playpause: `<path ${SOLID} d="M2.5 6l9 6-9 6z"/><rect ${FILL} x="14" y="5.5" width="3.2" height="13" rx="1"/><rect ${FILL} x="19" y="5.5" width="3.2" height="13" rx="1"/>`,
	faster: `<path ${line(4.4)} d="M12 5v14M5 12h14"/>`,
	slower: `<path ${line(4.4)} d="M5 12h14"/>`,
	speed: `<path ${LINE} d="M3.5 18a8.5 8.5 0 1 1 17 0z"/><path ${line(2.6)} d="M12 16l4-5"/>`,
	nudge_up: `<path ${line(4.2)} d="M5 15.5l7-7 7 7"/>`,
	nudge_down: `<path ${line(4.2)} d="M5 8.5l7 7 7-7"/>`,
	top: `<path ${line(3.6)} d="M5 4.5h14"/><path ${line(4.2)} d="M6 17.5l6-6 6 6"/>`,
	next: `<path ${SOLID} d="M3 9.5h9V5l9 7-9 7v-4.5H3z"/>`,
	previous: `<path ${SOLID} d="M21 9.5h-9V5l-9 7 9 7v-4.5h9z"/>`,
	goto: `<path ${SOLID} d="M2.5 9.5h7V5.5l8 6.5-8 6.5v-4h-7z"/><rect ${FILL} x="18.5" y="4.5" width="3.2" height="15" rx="1"/>`,
	slides: `<rect ${LINE} x="2.5" y="4" width="19" height="13" rx="2"/><path ${LINE} d="M12 17v3.5M8 21h8"/>`,
	builds: `<path ${LINE} d="M4 6h16M4 12h11M4 18h6"/>`,
	powerpoint: `<rect ${THIN} x="2.5" y="3.5" width="19" height="13" rx="1.8"/><path ${LINE} d="M12 16.5v4M8.5 21h7"/><path ${line(2.6)} d="M8 13v-2.5M12 13V7.5M16 13v-4"/>`,
	video: cutOut(
		'v',
		`<path fill="#000" d="M10 9v6l5-3z"/>`,
		`<rect ${FILL} x="2.5" y="5" width="19" height="14" rx="3"/>`,
	),
	mic: `<rect ${FILL} x="8.5" y="2.5" width="7" height="11.5" rx="3.5"/><path ${line(2.4)} d="M5 11a7 7 0 0 0 14 0M12 18v3.5M8.5 21.5h7"/>`,
	mic_off:
		cutOut(
			'm',
			`<path stroke="#000" stroke-width="6" stroke-linecap="round" d="M3.5 3.5l17 17"/>`,
			`<rect ${FILL} x="8.5" y="2.5" width="7" height="11.5" rx="3.5"/><path ${line(2.4)} d="M5 11a7 7 0 0 0 14 0M12 18v3.5M8.5 21.5h7"/>`,
		) + `<path ${line(2.6)} d="M3.5 3.5l17 17"/>`,
	text_bigger: `<circle ${line(2.6)} cx="10.5" cy="10.5" r="7"/><path ${LINE} d="M15.8 15.8l5 5"/><path ${line(2.4)} d="M10.5 7.5v6M7.5 10.5h6"/>`,
	text_smaller: `<circle ${line(2.6)} cx="10.5" cy="10.5" r="7"/><path ${LINE} d="M15.8 15.8l5 5"/><path ${line(2.4)} d="M7.5 10.5h6"/>`,
	preset: `<rect ${THIN} x="4.5" y="2" width="15" height="20" rx="2"/><path ${line(1.8)} d="M8 8h8M8 12h8M8 16h8"/><circle ${FILL} cx="13.5" cy="8" r="1.7"/><circle ${FILL} cx="10" cy="12" r="1.7"/><circle ${FILL} cx="14.5" cy="16" r="1.7"/>`,
	bar: `<rect ${line(2.4)} x="2" y="6.5" width="20" height="11" rx="5.5"/><circle ${FILL} cx="16.5" cy="12" r="3.3"/>`,
	ontop: `<path ${SOLID} d="M12 3l9 4.5-9 4.5-9-4.5z"/><path ${line(2.6)} d="M3 12l9 4.5 9-4.5M3 16.5L12 21l9-4.5"/>`,
	fullscreen: `<path ${LINE} d="M3 8.5V5a2 2 0 0 1 2-2h3.5M15.5 3H19a2 2 0 0 1 2 2v3.5M21 15.5V19a2 2 0 0 1-2 2h-3.5M8.5 21H5a2 2 0 0 1-2-2v-3.5"/>`,
	settings: cutOut(
		's',
		`<circle fill="#000" cx="12" cy="12" r="3"/>`,
		`<circle ${FILL} cx="12" cy="12" r="6.8"/>` +
			[0, 45, 90, 135, 180, 225, 270, 315]
				.map((r) => `<rect ${FILL} x="10" y="1.8" width="4" height="5" rx="1.2" transform="rotate(${r} 12 12)"/>`)
				.join(''),
	),
	link: `<path ${line(2.8)} d="M10 14a4.5 4.5 0 0 0 6.4 0l3-3a4.5 4.5 0 0 0-6.4-6.4l-1 1"/><path ${line(2.8)} d="M14 10a4.5 4.5 0 0 0-6.4 0l-3 3a4.5 4.5 0 0 0 6.4 6.4l1-1"/>`,
}

// ---- Your own icons (for example PNGs from The Noun Project) ----
//
// Put a PNG in companion/icons named after the icon it replaces, such as
// play.png or mic.png (the names above). A new name adds a new icon.
// The whole picture is used, with its own space round the edges (made for
// 512 x 512 PNGs), and made white so it matches the other icons. Name it play.keep.png to keep its own colours.
// A black icon on a plain white background works too: the white is
// made clear.

const ICON_DIR = path.join(__dirname, '..', 'icons')

/** Width and height from a PNG's header. */
function pngSize(png) {
	if (png.subarray(1, 4).toString() !== 'PNG') throw new Error('not a PNG file')
	return { w: png.readUInt32BE(16), h: png.readUInt32BE(20) }
}

const toWhite = '0 0 0 0 1  0 0 0 0 1  0 0 0 0 1  0 0 0 1 0'
// For pictures with no clear background: dark parts become white, light parts clear.
const darkToWhite = '0 0 0 0 1  0 0 0 0 1  0 0 0 0 1  -0.333 -0.333 -0.333 0 1'

/** Turns a PNG file into an SVG body (in its own coordinates) and a square viewBox. */
function svgFromPng(file) {
	const png = fs.readFileSync(file)
	const { w, h } = pngSize(png)
	const href = 'data:image/png;base64,' + png.toString('base64')
	const image = `<image href="${href}" width="${w}" height="${h}"/>`
	const keep = /\.keep\.png$/i.test(file)

	// Look at the pixels to find the background and the picture's edges.
	const scale = Math.min(1, 512 / Math.max(w, h))
	const sw = Math.max(1, Math.round(w * scale))
	const sh = Math.max(1, Math.round(h * scale))
	const raw = new Resvg(
		`<svg xmlns="http://www.w3.org/2000/svg" width="${sw}" height="${sh}" viewBox="0 0 ${w} ${h}">${image}</svg>`,
	).render().pixels
	const at = (x, y) => (y * sw + x) * 4
	// A couple of pixels in, as the very edge is softened when scaled.
	const e = Math.min(2, sw - 1, sh - 1)
	const corners = [at(e, e), at(sw - 1 - e, e), at(e, sh - 1 - e), at(sw - 1 - e, sh - 1 - e)]
	const solidBackground = corners.every((i) => raw[i + 3] > 240)
	if (solidBackground && !keep) {
		const [r, g, b] = raw.subarray(corners[0], corners[0] + 3)
		if (r + g + b < 384) throw new Error('it has a dark background; use one with a clear or white background')
	}

	// The whole picture is used, space round the edges included (Noun Project
	// PNGs are 512 x 512). A picture that is not square is centred in a square.
	const side = Math.max(w, h)
	const viewBox = [(w - side) / 2, (h - side) / 2, side, side].join(' ')

	let body = image
	if (!keep || solidBackground) {
		const matrix = solidBackground ? (keep ? null : darkToWhite) : toWhite
		if (matrix) {
			body =
				`<filter id="c" x="0" y="0" width="100%" height="100%" color-interpolation-filters="sRGB">` +
				`<feColorMatrix type="matrix" values="${matrix}"/></filter><g filter="url(#c)">${image}</g>`
		}
	}
	return { body, viewBox }
}

const sources = {}
for (const [name, body] of Object.entries(icons)) sources[name] = { body, viewBox: ICON_VIEWBOX }
const own = []
if (fs.existsSync(ICON_DIR)) {
	for (const file of fs.readdirSync(ICON_DIR).sort()) {
		const match = /^([a-z0-9_]+)(\.keep)?\.png$/i.exec(file)
		if (!match) continue
		const name = match[1].toLowerCase()
		try {
			sources[name] = svgFromPng(path.join(ICON_DIR, file))
			own.push(name + (icons[name] ? '' : ' (new)'))
		} catch (err) {
			console.warn(`Skipped icons/${file}: ${err.message}`)
		}
	}
}

const SIZES = { ICONS: ICON_SIZE }

let out =
	'// Made by tools/make-icons.cjs. Do not edit: change the icon there (or in the icons folder) and run `npm run icons`.\n' +
	"// Each value is a PNG as base64, for a button style's png64.\n"
for (const [constName, size] of Object.entries(SIZES)) {
	out += `\nexport const ${constName} = {\n`
	for (const [name, { body, viewBox }] of Object.entries(sources)) {
		const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${viewBox}" width="${size}" height="${size}"><g opacity="${ICON_OPACITY}">${body}</g></svg>`
		const png = new Resvg(svg, { fitTo: { mode: 'width', value: size } }).render().asPng()
		out += `\t${name}: '${Buffer.from(png).toString('base64')}',\n`
		if (process.argv.includes('--preview')) {
			const dir = path.join(__dirname, '..', 'icon-preview')
			fs.mkdirSync(dir, { recursive: true })
			fs.writeFileSync(path.join(dir, `${name}-${size}.png`), png)
		}
	}
	out += '}\n'
}
fs.writeFileSync(path.join(__dirname, '..', 'src', 'icons.js'), out)
console.log(`Wrote ${Object.keys(sources).length} icons to src/icons.js`)
if (own.length) console.log('From the icons folder: ' + own.join(', '))
