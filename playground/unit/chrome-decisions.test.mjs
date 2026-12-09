import assert from 'node:assert/strict';
import {afterEach, test} from 'node:test';
import {chromeAvailability, chromeTransport, prepareChrome} from '../src/chrome-decisions.ts';

const original = globalThis.DecisionModel;
afterEach(() => { if (original) globalThis.DecisionModel=original; else delete globalThis.DecisionModel; });
const boolean = {type:'noul',instructions:'Is this true?'};
async function evaluate(questions, onError=()=>{}) {
  const response=await chromeTransport(new AbortController().signal,onError)({state:{text:'Evidence'},questions}).response;
  return JSON.parse(await response.body());
}

test('availability probes do not create or download models and preserve unknown states', async () => {
  delete globalThis.DecisionModel;
  assert.equal(await chromeAvailability(),'unavailable');
  for (const state of ['available','downloadable','downloading','unavailable']) {
    globalThis.DecisionModel={availability:async()=>state,create:()=>assert.fail('must not create')};
    assert.equal(await chromeAvailability(),state);
  }
  globalThis.DecisionModel={availability:async()=>'unknown'};
  await assert.rejects(chromeAvailability(),/unknown/);
});

test('typed answers preserve probabilities rather than winning-label confidence or default score scales', async () => {
  let destroyed=0;
  globalThis.DecisionModel={create:async({questions})=>({
    decide:async input=>{
      assert.deepEqual(JSON.parse(input),{text:'Evidence'});
      assert.deepEqual(questions.find(q=>q.id==='rating').options,[{label:'0',description:'Minimum (0)'},{label:'1',description:'Maximum (1)'}]);
      return {
        truth:{label:'false',confidence:0.9,probabilities:{true:0.1,false:0.9}},
        rating:{score:5,expectedScore:5,probabilities:{'0':0.7,'1':0.3}},
        category:{probabilities:{a:0.4,b:0.6}},
      };
    },destroy:()=>destroyed++,
  })};
  const result=await evaluate({truth:boolean,rating:{type:'score',instructions:'Rate it',criteria:['Minimum (0)','Maximum (1)']},category:{type:'choice',instructions:'Choose',criteria:{a:null,b:'Second'}}});
  assert.deepEqual(result.answers,{truth:{type:'noul',noul:0.1},rating:{type:'score',score:0.3},category:{type:'choice',probabilities:{a:0.4,b:0.6}}});
  assert.equal(destroyed,1);
});

test('schemas are batched within Chrome limits without dropping questions', async () => {
  const batches=[];
  let destroyed=0;
  globalThis.DecisionModel={create:async({questions})=>{
    batches.push(questions.length);
    return {decide:async()=>Object.fromEntries(questions.map(q=>[q.id,{probabilities:{true:0.8,false:0.2}}])),destroy:()=>destroyed++};
  }};
  const result=await evaluate(Object.fromEntries(Array.from({length:33},(_,i)=>[`q${i}`,boolean])));
  assert.deepEqual(batches,[16,16,1]);
  assert.equal(Object.keys(result.answers).length,33);
  assert.equal(destroyed,3);
});

test('missing or malformed probability evidence fails and destroys its session', async () => {
  for (const value of [undefined,{probabilities:{true:0.8}},{probabilities:{true:1.1,false:-0.1}},{probabilities:{true:0.8,false:0.8}},{probabilities:{true:NaN,false:0.2}}]) {
    let destroyed=0;
    const errors=[];
    globalThis.DecisionModel={create:async()=>({decide:async()=>({q:value}),destroy:()=>destroyed++})};
    await assert.rejects(evaluate({q:boolean},e=>errors.push(e)),/invalid probabilities/);
    assert.equal(destroyed,1);
    assert.match(errors[0],/Chrome Decisions API/);
  }
});

test('abort cancels pending inference and releases its model session', async () => {
  let started;
  const ready=new Promise(resolve=>{started=resolve;});
  let destroyed=0;
  globalThis.DecisionModel={create:async()=>({decide:(_, {signal})=>new Promise((_,reject)=>{
    signal.addEventListener('abort',()=>reject(new DOMException('Cancelled','AbortError')),{once:true});
    started();
  }),destroy:()=>destroyed++})};
  const abort=new AbortController();
  const request=chromeTransport(abort.signal,()=>assert.fail('cancellation is not a provider failure'))({state:'x',questions:{q:boolean}});
  await ready;
  abort.abort();
  await assert.rejects(request.response,{name:'AbortError'});
  assert.ok(destroyed>=1);
});

test('preparation creates a session from the user action without evaluating content', async () => {
  let created=false, destroyed=false;
  globalThis.DecisionModel={create:({signal})=>{
    assert.equal(signal.aborted,false);
    created=true;
    return Promise.resolve({destroy:()=>{destroyed=true;},decide:()=>assert.fail('preparation must not infer')});
  }};
  const pending=prepareChrome(new AbortController().signal,()=>{});
  assert.equal(created,true);
  await pending;
  assert.equal(destroyed,true);
});
