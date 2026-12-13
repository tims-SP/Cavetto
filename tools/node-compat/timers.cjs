const {timer,clear}=require('./bridge.cjs');
module.exports={setTimeout:(f,m,...a)=>timer(f,m,false,a),clearTimeout:clear,setInterval:(f,m,...a)=>timer(f,m,true,a),clearInterval:clear,setImmediate:(f,...a)=>timer(f,1,false,a),clearImmediate:clear};
