// Pin the exact upstream browserify-zlib source before adding bounded
// allocations to its existing streaming and synchronous codec loops.
const fs=require('node:fs'),crypto=require('node:crypto'),path=require('node:path');
const digest='8e31cb517da61bd455e1b3e45f2dbb83a5bf70f0ccc4e0e4a983d14bb2820ad2';
function replaceExactly(source,old,next){
 if(source.split(old).length!==2)throw Error('browserify-zlib patch anchor changed');
 return source.replace(old,next);
}
module.exports={
 name:'pinned-codec-budgets',
 setup(build){
  // pako 1.0.11's stored (level 0) path reports NEED_MORE after a complete
  // block, preventing deflate() from writing the requested sync/full marker.
  build.onLoad({filter:/pako[\\/]lib[\\/]zlib[\\/]deflate\.js$/},args=>{
   const source=fs.readFileSync(args.path,'utf8');
   if(crypto.createHash('sha256').update(source).digest('hex')!=='4b9b71ae7f42e506fe1fb134f1c21b944ef2b7ef79667ba1fe59eb963c353d22')
    throw Error('pako source digest mismatch, review stored-block flush');
   const start=source.indexOf('function deflate_stored(');
   const end=source.indexOf('\n}',start);
   const block=source.slice(start,end);
   if(start<0||!block.endsWith('  return BS_NEED_MORE;'))throw Error('pako stored-block anchor changed');
   const contents=source.slice(0,start)+block.replace(/return BS_NEED_MORE;$/, 'return BS_BLOCK_DONE;')+source.slice(end);
   return {contents,loader:'js',resolveDir:path.dirname(args.path)};
  });
  build.onLoad({filter:/browserify-zlib[\\/]lib[\\/]index\.js$/},args=>{
   let s=fs.readFileSync(args.path,'utf8');
   const hash=crypto.createHash('sha256').update(s).digest('hex');
   if(hash!==digest)throw Error('browserify-zlib source digest mismatch; review resource-budget patch');
   s=replaceExactly(s,'  this._opts = opts = opts || {};',`  this._opts = opts = opts || {};
  // Cavetto provider policy: bound per-stream output and chunk allocation.
  var cavettoMax = opts.maxOutputLength === undefined ? 64 * 1024 * 1024 : opts.maxOutputLength;
  if (!Number.isSafeInteger(cavettoMax) || cavettoMax < 1) {
    var e = new RangeError('invalid maxOutputLength'); e.code = 'ERR_OUT_OF_RANGE'; throw e;
  }
  if (opts.chunkSize !== undefined && (!Number.isSafeInteger(opts.chunkSize) || opts.chunkSize < 64 || opts.chunkSize > 65536)) {
    var e = new RangeError('codec chunk allocation budget'); e.code = 'ERR_OUT_OF_RANGE'; throw e;
  }
  this._cavettoOutputLimit = Math.min(cavettoMax, 64 * 1024 * 1024);
  this._cavettoProduced = 0;`);
   s=replaceExactly(s,'  var async = typeof cb === \'function\';',`  var async = typeof cb === 'function';
  if (chunk && chunk.length > 8 * 1024 * 1024) {
    var inputError = new RangeError('bounded codec input'); inputError.code = 'EFBIG';
    this._hadError = true; _close(this);
    if (async) { cb(inputError); return; }
    throw inputError;
  }`);
   s=replaceExactly(s,'  this._processChunk(chunk, flushFlag, cb);',`  // A streaming caller may provide a large existing buffer. Process it
  // incrementally instead of rejecting legitimate large files or doing one
  // unbounded codec turn. Only the final subchunk receives the requested flush.
  if (chunk && chunk.length > 1024 * 1024) {
    var self = this, offset = 0;
    function next(err) {
      if (err || self.destroyed || offset >= chunk.length) { cb(err); return; }
      var part = chunk.subarray(offset, Math.min(chunk.length, offset + 1024 * 1024));
      offset += part.length;
      self._processChunk(part, offset === chunk.length ? flushFlag : binding.Z_NO_FLUSH, next);
    }
    next();
    return;
  }
  if (this.destroyed) return cb();
  this._processChunk(chunk, flushFlag, cb);`);
   s=replaceExactly(s,'    if (self._hadError) return;',`    if (self._hadError) return;
    if (async && self.destroyed) { _close(self); cb(); return false; }`);
   s=replaceExactly(s,'        self.push(out);',`        self.push(out);
        if (self.destroyed) { _close(self); cb(); return false; }`);
   s=replaceExactly(s,'Zlib.prototype.reset = function () {',`Zlib.prototype._destroy = function(err, cb) {
  _close(this);
  cb(err);
};
Zlib.prototype.reset = function () {
  if (this._handle && this._handle.mode === binding.GZIP && this._cavettoProduced > 0) {
    this._incompleteGzipFrame = true;
  }`);
   s=replaceExactly(s,'  var ws = this._writableState;\n  var ending =',`  if (this._incompleteGzipFrame) {
    var err = new Error('Cannot resume an incomplete gzip frame after reset');
    err.code = 'ERR_ZLIB_INCOMPLETE_FRAME';
    return cb(err);
  }
  var ws = this._writableState;
  var ending =`);
   s=replaceExactly(s,'    if (have > 0) {\n      var out =',`    if (have > 0) {
      // Check before allocating, pushing, or appending the produced chunk.
      if (have > self._cavettoOutputLimit - self._cavettoProduced) {
        var limitError = new RangeError('bounded codec output');
        limitError.code = 'ERR_BUFFER_TOO_LARGE';
        self._hadError = true; _close(self);
        if (async) { cb(limitError); return false; }
        throw limitError;
      }
      self._cavettoProduced += have;
      var out =`);
   return {contents:s,loader:'js',resolveDir:path.dirname(args.path)};
  });
 }
};
