// Spec: docs/specs/node-compat.md
const fs = require('fs')
const path = require('path')

module.exports = function installStreamSources(build) {
  const targets = [
    'readable-stream/lib/internal/streams/readable.js',
    'readable-stream/lib/internal/streams/writable.js',
    'readable-stream/lib/internal/streams/duplexify.js',
    'readable-stream/lib/internal/streams/pipeline.js',
    'readable-stream/lib/stream.js'
  ]

  for (const request of targets) {
    const real = fs.realpathSync(require.resolve(request))
    const isReadable = request.endsWith('/readable.js')
    const isStream = request.endsWith('/lib/stream.js')
    const isDuplexify = request.endsWith('/duplexify.js')
    const isPipeline = request.endsWith('/pipeline.js')

    build.onLoad({ filter: /(readable|writable|stream|duplexify|pipeline)[.]js$/, namespace: 'file' }, (args) => {
      if (fs.realpathSync(args.path) !== real) return null

      let source = fs.readFileSync(real, 'utf8')

      if (isPipeline) {
        return { contents: patchPipeline(source, real), loader: 'js', resolveDir: path.dirname(real) }
      }

      if (isStream) {
        // compose must return the underlying pipeline result without Readable.from wrapping
        source = replaceUnique(
          source,
          '    return Stream.Readable.from(ReflectApply(op, this, args))',
          "    if (key === 'compose') return ReflectApply(op, this, args)\n    return Stream.Readable.from(ReflectApply(op, this, args))",
          real
        )
        return { contents: source, loader: 'js', resolveDir: path.dirname(real) }
      }

      if (isDuplexify) {
        // If either side fails the other endpoint must see that error.
        source = replaceUnique(source,
          'readable = false\n      if (err) {\n        destroyer(r, err)',
          'readable = false\n      if (err) {\n        destroyer(w, err)', real)
        // An async sink that exits before finalization must stop the producer.
        source = replaceUnique(source, 'let d\n      const promise = FunctionPrototypeCall(',
          'let d\n      let finalStarted = false\n      const promise = FunctionPrototypeCall(', real)
        source = replaceUnique(source, "throw new ERR_INVALID_RETURN_VALUE('nully', 'body', val)\n          }",
          "throw new ERR_INVALID_RETURN_VALUE('nully', 'body', val)\n          }\n          if (!finalStarted) destroyer(d)", real)
        source = replaceUnique(source, 'final(cb) {\n          final(async () => {',
          'final(cb) {\n          finalStarted = true\n          final(async () => {', real)
        return { contents: source, loader: 'js', resolveDir: path.dirname(real) }
      }

      source = patchChunkHandling(source, isReadable, real)

      // Both state constructors must reject explicit invalid encodings.
      source = replaceUnique(source, `  this.defaultEncoding = (options && options.defaultEncoding) || 'utf8'`,
        `  const encodingOption = options?.defaultEncoding ?? 'utf8'
  if (!Buffer.isEncoding(encodingOption)) throw new ERR_UNKNOWN_ENCODING(encodingOption)
  this.defaultEncoding = encodingOption`, real)

      if (isReadable) {
        source = patchReadableEnd(source, real)
        source = replaceUnique(
          source,
          '    ERR_STREAM_PUSH_AFTER_EOF,\n',
          '    ERR_STREAM_PUSH_AFTER_EOF,\n    ERR_UNKNOWN_ENCODING,\n',
          real
        )
        source = replaceUnique(source, '    const ret = dest.write(chunk)\n',
          '    let ret\n    try {\n      ret = dest.write(chunk)\n    } catch (err) {\n      unpipe()\n      dest.destroy(err)\n      return\n    }\n', real)
      } else {
        source = replaceUnique(source, '      errorOrDestroy(stream, err !== null && err !== undefined ? err : ERR_MULTIPLE_CALLBACK())',
          '      errorOrDestroy(stream, err !== null && err !== undefined ? err : new ERR_MULTIPLE_CALLBACK())', real)
      }

      return { contents: source, loader: 'js', resolveDir: path.dirname(real) }
    })
  }
}

function patchPipeline(source, real) {
  // A stream error or an early destination close triggers teardown. Its
  // end-of-stream observer or pump still owns the completion count.
  source = replaceUnique(source, '  function finishImpl(err, final) {',
    '  function fail(err) { finishImpl(err, false) }\n  function finishImpl(err, final) {', real)
  source = replaceUnique(source, "err.code !== 'ERR_STREAM_PREMATURE_CLOSE') {\n          finish(err)",
    "err.code !== 'ERR_STREAM_PREMATURE_CLOSE') {\n          fail(err)", real)
  source = replaceUnique(source, 'pipe(ret, stream, finish, {', 'pipe(ret, stream, finish, fail, {', real)
  source = replaceUnique(source, 'function pipe(src, dst, finish, {', 'function pipe(src, dst, finish, fail, {', real)
  source = replaceUnique(source, 'finish(new ERR_STREAM_PREMATURE_CLOSE())',
    'fail(new ERR_STREAM_PREMATURE_CLOSE())', real)
  // A concrete stream error takes precedence over cancellation. Attach the
  // outer reason when creating the abort so every destroyed stage sees it.
  source = replaceUnique(source, "!error || error.code === 'ERR_STREAM_PREMATURE_CLOSE'",
    "!error || error.code === 'ERR_STREAM_PREMATURE_CLOSE' || error.name === 'AbortError'", real)
  return replaceUnique(source, 'finishImpl(new AbortError())',
    'finishImpl(new AbortError(undefined, { cause: outerSignal?.reason }))', real)
}

function patchReadableEnd(source, real) {
  // Unobserved synchronous EOF owes a single notification to a late listener.
  // An explicit read consumes it. Keep the flag private to the pinned source.
  source = replaceUnique(source, '  state.ended = true\n  if (state.sync) {',
    '  state.ended = true\n  if (state.sync && !state.flowing && !state.needReadable && !stream.listenerCount("readable")) {\n    state[pendingEof] = true\n    return\n  }\n  if (state.sync) {', real)
  source = replaceUnique(source, '  if (n !== 0) state.state &= ~kEmittedReadable',
    '  if (n !== 0) {\n    state.state &= ~kEmittedReadable\n    state[pendingEof] = false\n  }', real)
  source = replaceUnique(source, 'function onEofChunk(stream, state) {',
    "const pendingEof = Symbol('pendingEof')\nfunction onEofChunk(stream, state) {", real)
  let out = replaceUnique(
    source,
    `  for (const data of buffer) {
    content += decoder.write(data)
  }
  buffer.clear()`,
    `  for (const data of buffer) {
    content += decoder.write(data)
  }
  if (this._readableState.ended) content += decoder.end()
  buffer.clear()`,
    real
  )
  out = replaceUnique(
    out,
    `      debug('on readable', state.length, state.reading)
      if (state.length) {
        emitReadable(this)`,
    `      debug('on readable', state.length, state.reading)
      if (state.length || state[pendingEof]) {
        state[pendingEof] = false
        emitReadable(this)`,
    real
  )
  return out
}

function replaceUnique(source, from, to, file) {
  const idx = source.indexOf(from)
  if (idx === -1 || source.indexOf(from, idx + from.length) !== -1) {
    throw new Error(`installStreamSources: unique match failed in ${file}`)
  }
  return source.slice(0, idx) + to + source.slice(idx + from.length)
}

function patchChunkHandling(source, isReadable, real) {
  const binaryLines =
    '    } else if (Stream._isUint8Array(chunk)) {\n' +
    '      chunk = Stream._uint8ArrayToBuffer(chunk)'
  const patchedBinary =
    '    } else if (ArrayBuffer.isView(chunk)) {\n' +
    '      chunk = Buffer.from(chunk.buffer, chunk.byteOffset, chunk.byteLength)'
  source = replaceUnique(source, binaryLines, patchedBinary, real)

  if (isReadable) {
    return source
  }

  source = replaceUnique(
    source,
    "  if (typeof encoding === 'function') {\n" +
      '    cb = encoding\n' +
      '    encoding = state.defaultEncoding\n' +
      '  } else {\n' +
      '    if (!encoding) encoding = state.defaultEncoding\n' +
      "    else if (encoding !== 'buffer' && !Buffer.isEncoding(encoding)) throw new ERR_UNKNOWN_ENCODING(encoding)\n" +
      "    if (typeof cb !== 'function') cb = nop\n" +
      '  }',
    "  if (typeof encoding === 'function') {\n" +
      '    cb = encoding\n' +
      '    encoding = undefined\n' +
      '  }\n' +
      "  if (typeof cb !== 'function') cb = nop\n" +
      '  if (!state.objectMode) {\n' +
      '    if (!encoding) encoding = state.defaultEncoding\n' +
      "    else if ((encoding !== 'buffer' || typeof chunk === 'string') && !Buffer.isEncoding(encoding)) throw new ERR_UNKNOWN_ENCODING(encoding)\n" +
      '  }', real
  )

  source = replaceUnique(
    source,
    '    onfinishCallbacks[i]()',
    '    onfinishCallbacks[i](null)', real
  )

  return source
}
