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
  const evalArg=argv[i];
  if(evalArg!=="-e"&&evalArg!=="--eval"&&evalArg!=="-pe"&&evalArg!=="-p"&&evalArg!=="--print"){
    throw Error("Expected fixed eval arguments");
  }
  if(argv.length!==i+2)throw Error("Expected fixed eval arguments");
  const print=evalArg==="-pe"||evalArg==="-p"||evalArg==="--print";
  if(print && inputType!=="commonjs")throw Error("Unsupported print input type");
  return {inputType,code:argv[i+1],print};
}

function preparePrintSource(code){
  const babel=require("@babel/core");
  const ast=babel.parseSync(code,{babelrc:false,configFile:false,sourceType:"script"});
  const last=ast?.program.body.at(-1);
  if(last?.type!=="ExpressionStatement")throw Error("Expected a final print expression");
  const expr=last.expression;
  const expressionCode=code.slice(expr.start,expr.end);
  return code.slice(0,last.start)+";console.log(("+expressionCode+"));"+code.slice(last.end);
}

async function compileOne({inputType,code,print}){
  const source=print?preparePrintSource(code):code;
  // Never resolve imports relative to the build host's working directory.
  const builtinsOnly={name:"fixed-program",setup(build){
    build.onResolve({filter:/.*/},args=>({errors:[{text:"Unsupported child import "+args.path}]}));
  }};
  const result=await esbuild.build({...base,stdin:{contents:source,sourcefile:inputType==="module"?"[eval].mjs":"[eval].cjs"},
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
