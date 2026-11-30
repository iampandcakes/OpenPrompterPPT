// A very small OSC encoder and decoder: just enough for OpenPrompterPPT.
// Supports int (i), float (f) and string (s) arguments.

function padded(buffer) {
	const extra = 4 - (buffer.length % 4)
	return Buffer.concat([buffer, Buffer.alloc(extra === 0 ? 4 : extra)])
}

function oscString(text) {
	// A string ends with at least one zero byte, then pads to 4 bytes.
	return padded(Buffer.from(String(text), 'utf8'))
}

/**
 * Builds one OSC message.
 * @param {string} address such as "/prompter/play"
 * @param {Array<{type: 'i'|'f'|'s', value: number|string}>} args
 */
export function encodeMessage(address, args = []) {
	const parts = [oscString(address), oscString(',' + args.map((a) => a.type).join(''))]
	for (const arg of args) {
		if (arg.type === 'i') {
			const b = Buffer.alloc(4)
			b.writeInt32BE(Math.round(Number(arg.value)) | 0)
			parts.push(b)
		} else if (arg.type === 'f') {
			const b = Buffer.alloc(4)
			b.writeFloatBE(Number(arg.value))
			parts.push(b)
		} else {
			parts.push(oscString(arg.value))
		}
	}
	return Buffer.concat(parts)
}

function readString(buffer, offset) {
	let end = offset
	while (end < buffer.length && buffer[end] !== 0) end++
	const text = buffer.toString('utf8', offset, end)
	const next = end + 4 - (end % 4)
	return { text, next }
}

/**
 * Reads one OSC message (bundles are not needed here and are ignored).
 * @returns {{address: string, args: Array<number|string>} | null}
 */
export function decodeMessage(buffer) {
	try {
		if (buffer.length < 4 || buffer[0] !== 0x2f) return null // must start with "/"
		const address = readString(buffer, 0)
		let offset = address.next
		const args = []
		if (offset >= buffer.length) return { address: address.text, args }
		const tags = readString(buffer, offset)
		offset = tags.next
		for (const tag of tags.text.slice(1)) {
			if (tag === 'i') {
				args.push(buffer.readInt32BE(offset))
				offset += 4
			} else if (tag === 'f') {
				args.push(buffer.readFloatBE(offset))
				offset += 4
			} else if (tag === 's') {
				const s = readString(buffer, offset)
				args.push(s.text)
				offset = s.next
			} else if (tag === 'T' || tag === 'F') {
				args.push(tag === 'T' ? 1 : 0)
			} else {
				break // a type we do not read; stop here
			}
		}
		return { address: address.text, args }
	} catch {
		return null
	}
}
