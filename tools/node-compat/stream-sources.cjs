// Spec: docs/specs/node-compat.md
const fs = require('fs')
const path = require('path')

module.exports = function installStreamSources(build) {
  const targets = [
    'readable-stream/lib/internal/streams/readable.js',
    'readable-stream/lib/internal/streams/writable.js'
  ]

  for (const request of targets) {
    const real = fs.realpathSync(require.resolve(request))
    const isReadable = request.endsWith('/readable.js')

    build.onLoad({ filter: /(readable|writable)[.]js$/, namespace: 'file' }, (args) => {
      if (fs.realpathSync(args.path) !== real) return null

      let source = fs.readFileSync(real, 'utf8')

      // Both state constructors must reject explicit invalid encodings.
      source = replaceUnique(source, `  this.defaultEncoding = (options && options.defaultEncoding) || 'utf8'`,
        `  const encodingOption = options?.defaultEncoding ?? 'utf8'
  if (!Buffer.isEncoding(encodingOption)) throw new ERR_UNKNOWN_ENCODING(encodingOption)
  this.defaultEncoding = encodingOption`, real)

      if (isReadable) {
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

function replaceUnique(source, from, to, file) {
  const idx = source.indexOf(from)
  if (idx === -1 || source.indexOf(from, idx + from.length) !== -1) {
    throw new Error(`installStreamSources: unique match failed in ${file}`)
  }
  return source.slice(0, idx) + to + source.slice(idx + from.length)
}
