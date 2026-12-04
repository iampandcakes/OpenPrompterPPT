// Keeps a working PowerPoint link from flashing a problem for a split second.
//
// While a slideshow closes, OpenPrompterPPT can report "no deck" for a moment
// before it reports edit mode. So when the link goes from working to a problem,
// the PowerPoint parts of the status (link, mode, slide...) are held as they
// were for HOLD_MS. If the link is working again by then, nothing flashes.
// Everything else (playing, speed, voice...) still updates straight away.

export const HOLD_MS = 1200

const POWERPOINT_FIELDS = ['connection', 'mode', 'slide', 'total', 'builds', 'buildsTotal', 'pptFocused']

export class SteadyStatus {
	/**
	 * @param {(status: object) => void} show called with the status to show
	 * @param {{ setTimeout: Function, clearTimeout: Function }} [timers]
	 */
	constructor(show, timers = globalThis) {
		this.show = show
		this.timers = timers
		this.shown = {}
		this.latest = {}
		this.timer = null
	}

	/** A new status from OpenPrompterPPT. */
	update(status) {
		this.latest = status
		const problem = status.connection && status.connection !== 'ok'
		if (problem && (this.shown.connection === 'ok' || this.timer)) {
			// Hold the PowerPoint parts as they were, show the rest now.
			if (!this.timer) this.timer = this.timers.setTimeout(() => this.release(), HOLD_MS)
			const held = { ...status }
			for (const key of POWERPOINT_FIELDS) held[key] = this.shown[key]
			this.display(held)
			return
		}
		this.cancel()
		this.display(status)
	}

	/** The hold ran out: show the latest status as it is. */
	release() {
		this.timer = null
		this.display(this.latest)
	}

	cancel() {
		if (this.timer) this.timers.clearTimeout(this.timer)
		this.timer = null
	}

	display(status) {
		this.shown = status
		this.show(status)
	}
}
