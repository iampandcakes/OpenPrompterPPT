import dgram from 'node:dgram'
import { InstanceBase, InstanceStatus } from '@companion-module/base'
import { UpgradeScripts } from './upgrades.js'
import { UpdateActions } from './actions.js'
import { UpdateFeedbacks } from './feedbacks.js'
import { UpdateVariableDefinitions, variableValuesFrom } from './variables.js'
import { UpdatePresets, presetConfigFields } from './presets.js'
import { encodeMessage, decodeMessage } from './osc.js'
import { SteadyStatus } from './steady.js'

export { UpgradeScripts }

// How often to ask OpenPrompterPPT for its status. Each request also keeps
// this connection on its list, so it keeps sending changes to us.
const SUBSCRIBE_EVERY_MS = 3000
// With no reply for this long, the connection shows as not connected.
const LOST_AFTER_MS = 8000

const DEFAULT_PORT = 9000

export default class OpenPrompterInstance extends InstanceBase {
	constructor(internal) {
		super(internal)
		/** The latest status from OpenPrompterPPT (empty until it replies). */
		this.state = {}
		this.connected = false
		this.lastReply = 0
		this.socket = null
		this.timer = null
		this.steady = new SteadyStatus((status) => this.showStatus(status))
	}

	async init(config) {
		this.config = config
		this.updateActions()
		this.updateFeedbacks()
		this.updateVariableDefinitions()
		this.updatePresets()
		this.setVariableValues(variableValuesFrom(this.state, false))
		this.start()
	}

	async destroy() {
		this.stop(true)
	}

	async configUpdated(config) {
		this.stop(true)
		this.config = config
		this.updatePresets()
		this.state = {}
		this.steady = new SteadyStatus((status) => this.showStatus(status))
		this.connected = false
		this.start()
	}

	getConfigFields() {
		return [
			{
				type: 'static-text',
				id: 'info',
				width: 12,
				label: 'OpenPrompterPPT',
				value:
					'Enter the address of the computer running OpenPrompterPPT (127.0.0.1 if it is this computer) ' +
					'and its OSC port, shown in OpenPrompterPPT under Settings > Network.',
			},
			{
				type: 'textinput',
				id: 'host',
				label: 'OpenPrompterPPT computer address',
				width: 8,
				default: '127.0.0.1',
			},
			{
				type: 'number',
				id: 'port',
				label: 'OSC port',
				width: 4,
				default: DEFAULT_PORT,
				min: 1024,
				max: 65535,
			},
			{
				type: 'checkbox',
				id: 'feedback',
				label: 'Ask OpenPrompterPPT for its status (button lights and variables)',
				width: 12,
				default: true,
			},
			...presetConfigFields(),
		]
	}

	host() {
		return String(this.config?.host || '').trim()
	}

	port() {
		const port = Number(this.config?.port)
		return port >= 1 && port <= 65535 ? port : DEFAULT_PORT
	}

	start() {
		if (!this.host()) {
			this.updateStatus(InstanceStatus.BadConfig, 'Enter the OpenPrompterPPT computer address')
			return
		}

		const socket = dgram.createSocket('udp4')
		this.socket = socket
		socket.on('error', (err) => {
			this.log('error', 'Network error: ' + err.message)
			this.updateStatus(InstanceStatus.UnknownError, err.message)
		})
		socket.on('message', (data) => this.onMessage(data))
		socket.bind(0, () => {
			if (this.socket !== socket) return
			if (this.config?.feedback === false) {
				// Sending only: we cannot tell if OpenPrompterPPT is there.
				this.updateStatus(InstanceStatus.Ok, 'Sending only (status turned off)')
				return
			}
			this.updateStatus(InstanceStatus.Connecting, 'Waiting for OpenPrompterPPT')
			this.subscribe()
			this.timer = setInterval(() => {
				this.subscribe()
				if (this.connected && Date.now() - this.lastReply > LOST_AFTER_MS) {
					this.setConnected(false)
				}
			}, SUBSCRIBE_EVERY_MS)
		})
	}

	stop(sayGoodbye) {
		this.steady.cancel()
		if (this.timer) clearInterval(this.timer)
		this.timer = null
		const socket = this.socket
		this.socket = null
		if (socket) {
			const close = () => {
				try {
					socket.close()
				} catch {
					// already closed
				}
			}
			if (sayGoodbye && this.host() && this.config?.feedback !== false) {
				try {
					socket.send(encodeMessage('/prompter/unsubscribe'), this.port(), this.host(), close)
				} catch {
					close()
				}
			} else {
				close()
			}
		}
	}

	subscribe() {
		this.sendRaw('/prompter/subscribe', [])
	}

	/** Sends one OSC message to OpenPrompterPPT. */
	sendRaw(address, args) {
		if (!this.socket || !this.host()) return
		try {
			this.socket.send(encodeMessage(address, args), this.port(), this.host())
		} catch (err) {
			this.log('warn', 'Could not send ' + address + ': ' + err.message)
		}
	}

	/** A command, with an optional number argument. */
	send(command, number) {
		const address = command.startsWith('/') ? command : '/prompter/' + command
		const args = []
		if (number !== undefined && number !== null && number !== '') {
			const value = Number(number)
			if (Number.isFinite(value)) args.push({ type: Number.isInteger(value) ? 'i' : 'f', value })
		}
		this.log('debug', 'send ' + address + (args.length ? ' ' + args[0].value : ''))
		this.sendRaw(address, args)
	}

	onMessage(data) {
		const message = decodeMessage(data)
		if (!message || message.address !== '/opppt/status') return
		let status
		try {
			status = JSON.parse(String(message.args[0] ?? '{}'))
		} catch {
			return
		}
		this.lastReply = Date.now()
		if (!this.connected) this.setConnected(true)
		this.steady.update(status)
	}

	/** Shows a status on the buttons (after SteadyStatus has smoothed it). */
	showStatus(status) {
		this.state = status
		if (!this.connected) return
		this.setVariableValues(variableValuesFrom(this.state, true))
		this.checkAllFeedbacks()
	}

	setConnected(connected) {
		this.connected = connected
		if (connected) {
			this.updateStatus(InstanceStatus.Ok)
		} else {
			this.updateStatus(InstanceStatus.ConnectionFailure, 'No reply from OpenPrompterPPT')
			this.setVariableValues(variableValuesFrom(this.state, false))
		}
		this.checkAllFeedbacks()
	}

	checkAllFeedbacks() {
		this.checkFeedbacks(...this.feedbackIds)
	}

	updateActions() {
		UpdateActions(this)
	}

	updateFeedbacks() {
		this.feedbackIds = UpdateFeedbacks(this)
	}

	updateVariableDefinitions() {
		UpdateVariableDefinitions(this)
	}

	updatePresets() {
		UpdatePresets(this)
	}
}
