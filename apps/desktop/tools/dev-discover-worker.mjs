import {parentPort,workerData} from 'node:worker_threads'
import {produce} from './dev-pipeline.mjs'
const {root,pins,kind}=workerData
await produce(root,pins,kind)
parentPort.postMessage('ready')
