// Spec: docs/specs/node-compat.md
// Compile only the operator's fixed Node argv at packaging time. The guest
// selects a complete argv and never supplies source for runtime evaluation.
const esbuild=require("esbuild");
const {base,app}=require("./build.cjs");

function parseArgv(argv){
  if(!Array.isArray(argv)||!argv.every(arg=>typeof arg==="string"&&!arg.includes("\0"))){
    throw new TypeError("Expected an array of command arguments");
  }
  let i=0,inputType="commonjs";
  if(argv[0]==="--input-type"){
    inputType=argv[1];
    i=2;
  }else if(argv[0]?.startsWith("--input-type=")){
    inputType=argv[0].slice("--input-type=".length);
    i=1;
  }
  if(inputType!=="module" && inputType!=="commonjs")throw Error("Invalid input type");
  if((argv[i]!=="-e"&&argv[i]!=="--eval")||argv.length!==i+2)throw Error("Expected fixed eval arguments");
  return {inputType,code:argv[i+1]};
}

async function compileOne({inputType,code}){
  // Never resolve imports relative to the build host's working directory.
  const builtinsOnly={name:"fixed-program",setup(build){
    build.onResolve({filter:/.*/},args=>({errors:[{text:"Unsupported child import "+args.path}]}));
  }};
  const result=await esbuild.build({...base,stdin:{contents:code,sourcefile:inputType==="module"?"[eval].mjs":"[eval].cjs"},
    plugins:[app,builtinsOnly],logLevel:"silent",write:false});
  return "process.execArgv=process.argv.splice(1);\ntry {\n"+result.outputFiles[0].text+
    "\n} catch (error) { process.stderr.write(String(error)+'\\n'); process.exit(1); }";
}

async function compilePrograms(main,commands){
  if(typeof main!=="string"||!main)throw TypeError("Expected main entry path");
  if(!Array.isArray(commands)||!commands.length)throw TypeError("Expected commands");
  const pairs=[];
  const seen=new Set();
  for(const args of commands){
    const parsed=parseArgv(args);
    const argv=args.slice();
    const key=JSON.stringify(argv);
    if(seen.has(key))throw Error("Duplicate command");
    seen.add(key);
    pairs.push([argv,await compileOne(parsed)]);
  }
  return [main,pairs];
}
module.exports={compilePrograms};
