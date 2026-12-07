// Variables shown on buttons, such as $(opppt:slide_text).

export function UpdateVariableDefinitions(self) {
	self.setVariableDefinitions({
		connected: { name: 'Connected to OpenPrompterPPT (Yes / No)' },
		scrolling: { name: 'Scrolling (Playing / Paused)' },
		speed: { name: 'Scroll speed (1 to 30)' },
		slide: { name: 'Current slide number' },
		slides_total: { name: 'Number of slides' },
		slide_text: { name: 'Slide, such as "3 / 12"' },
		slides_remaining: { name: 'Slides after this one' },
		builds: { name: 'Builds done on this slide' },
		builds_total: { name: 'Builds on this slide' },
		builds_remaining: { name: 'Builds left on this slide' },
		mode: { name: 'PowerPoint mode (Slideshow / Edit)' },
		powerpoint: { name: 'PowerPoint link (Connected / Not running / No deck / Lost)' },
		powerpoint_focus: { name: 'PowerPoint in focus (Yes / No)' },
		powerpoint_status: { name: 'PowerPoint link, with EDIT MODE on a second line when not in a slideshow' },
		voice: { name: 'Voice follow (Off / Listening / Paused ...)' },
		voice_follow: { name: 'Voice follow match (Following / Unsure / Waiting ...)' },
		text_size: { name: 'Text size (pixels)' },
		preset: { name: 'Name of the loaded preset' },
		video_position: { name: 'Video time played (m:ss)' },
		video_length: { name: 'Video length (m:ss)' },
		video_remaining: { name: 'Video time left (m:ss)' },
		video_status: { name: 'Video time left, or NOT PLAYING with no video' },
		document: { name: 'Open Word / PDF script name, or empty' },
		document_toggle: { name: 'What the script open / close button does next' },
		on_top: { name: 'Keep on top (On / Off)' },
		fullscreen: { name: 'Full screen (On / Off)' },
		top_bar: { name: 'Top bar (Shown / Hidden)' },
		role: { name: 'This copy is the host or a display laptop' },
		version: { name: 'OpenPrompterPPT version' },
	})
}

function mmss(seconds) {
	const total = Math.max(0, Math.round(Number(seconds) || 0))
	const m = Math.floor(total / 60)
	const s = total % 60
	return m + ':' + (s < 10 ? '0' : '') + s
}

const onOff = (v) => (v ? 'On' : 'Off')
const yesNo = (v) => (v ? 'Yes' : 'No')

function capitalise(text) {
	const t = String(text || '')
	return t ? t.charAt(0).toUpperCase() + t.slice(1) : ''
}

const POWERPOINT_TEXT = {
	ok: 'Connected',
	notRunning: 'Not running',
	noDeck: 'No deck open',
	lost: 'Lost',
}

/** Turns OpenPrompterPPT's status into variable values, in capitals to match the button labels. */
export function variableValuesFrom(s, connected) {
	const values = valuesFrom(s, connected)
	for (const [key, value] of Object.entries(values)) {
		if (typeof value === 'string') values[key] = value.toUpperCase()
	}
	return values
}

function valuesFrom(s, connected) {
	if (!connected) {
		return {
			connected: 'No',
			scrolling: '',
			speed: '',
			slide: '',
			slides_total: '',
			slide_text: '',
			slides_remaining: '',
			builds: '',
			builds_total: '',
			builds_remaining: '',
			mode: '',
			powerpoint: '',
			powerpoint_focus: '',
			powerpoint_status: '',
			voice: '',
			voice_follow: '',
			text_size: '',
			preset: '',
			video_position: '',
			video_length: '',
			video_remaining: '',
			video_status: '',
			document: '',
			document_toggle: '',
			on_top: '',
			fullscreen: '',
			top_bar: '',
			role: '',
			version: '',
		}
	}
	const slide = Number(s.slide) || 0
	const total = Number(s.total) || 0
	const builds = Number(s.builds) || 0
	const buildsTotal = Number(s.buildsTotal) || 0

	let voice = 'Off'
	if (s.voiceFollow) {
		if (s.voicePaused) voice = 'Paused'
		else voice = capitalise(s.voiceState === 'needsFiles' ? 'Needs setup' : s.voiceState || 'On')
	}

	return {
		connected: 'Yes',
		scrolling: s.playing ? 'Playing' : 'Paused',
		speed: Number(s.speed) || 0,
		slide: slide || '',
		slides_total: total || '',
		slide_text: slide ? slide + ' / ' + total : '-',
		slides_remaining: total ? Math.max(0, total - slide) : '',
		builds,
		builds_total: buildsTotal,
		builds_remaining: Math.max(0, buildsTotal - builds),
		mode: s.mode === 'show' ? 'Slideshow' : capitalise(s.mode),
		powerpoint: POWERPOINT_TEXT[s.connection] ?? String(s.connection || ''),
		powerpoint_focus: yesNo(s.pptFocused),
		// A slideshow is the normal state, so only edit mode is called out.
		// A Word / PDF document can be open in place of PowerPoint.
		powerpoint_status:
			s.mode === 'document'
				? 'Document'
				: (POWERPOINT_TEXT[s.connection] ?? String(s.connection || '')) +
					(s.connection === 'ok' && s.mode === 'edit' ? '\nEdit mode' : ''),
		voice,
		voice_follow: s.voiceFollow && !s.voicePaused ? capitalise(s.followState) : '',
		text_size: Number(s.textSize) || '',
		preset: String(s.preset || ''),
		video_position: s.videoPresent ? mmss(s.videoPosition) : '',
		video_length: s.videoPresent ? mmss(s.videoLength) : '',
		video_remaining: s.videoPresent ? mmss((Number(s.videoLength) || 0) - (Number(s.videoPosition) || 0)) : '',
		video_status: s.videoPresent ? mmss((Number(s.videoLength) || 0) - (Number(s.videoPosition) || 0)) : 'NOT PLAYING',
		document: s.mode === 'document' ? String(s.document || '') : '',
		document_toggle: s.mode === 'document' ? 'Back to\nPowerPoint' : 'Open\nscript',
		on_top: onOff(s.onTop),
		fullscreen: onOff(s.fullscreen),
		top_bar: s.bar ? 'Shown' : 'Hidden',
		role: capitalise(s.role),
		version: String(s.version || ''),
	}
}
