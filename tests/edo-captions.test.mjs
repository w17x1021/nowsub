import assert from 'node:assert/strict';
import { setTimeout } from 'node:timers/promises';
import { test } from 'node:test';
import { connectCaptionFeed } from '../web/edo-captions.mjs';

class Edo {
  version = 1;
  requests = [];

  subscribe(topic, handler) {
    this.requests.push(topic);
    this.handler = handler;
    return () => { this.handler = undefined; };
  }

  deliver(data) {
    this.handler?.(data);
  }
}

const empty = { type: 'caption', data: { text: '' } };
const caption = { type: 'caption', data: { text: '对端字幕' } };
const style = { type: 'style', data: { hold: 3 } };

test('a managed Edo widget waits for its role even without an active input', async () => {
  const edo = new Edo();
  const received = [];
  const local = () => assert.fail('Managed Edo widgets must not read local NowSub');
  connectCaptionFeed(edo, true, (...args) => received.push(args), local);
  assert.deepEqual(edo.requests, ['captions']);
  await setTimeout(450);
  edo.deliver([]);
  edo.deliver([style, caption]);
  edo.deliver([empty]);
  assert.deepEqual(received, [[style, true], [caption, true], [empty, true]]);
  connectCaptionFeed(undefined, true, () => {}, local);
});

test('an empty Edo acknowledgement wins over direct NowSub before any caption arrives', async () => {
  const edo = new Edo();
  connectCaptionFeed(edo, false, () => {}, () => assert.fail('Edo already accepted the subscription'));
  edo.deliver([]);
  await setTimeout(450);
});

test('a late Edo acknowledgement clears local state and blocks in-flight local frames', async () => {
  const edo = new Edo();
  const received = [];
  let stopped = false;
  let sendLocal;
  connectCaptionFeed(edo, false, (...args) => received.push(args), receive => {
    sendLocal = receive;
    return () => { stopped = true; };
  });
  edo.deliver({ messages: [] });
  await setTimeout(450);
  const localStyle = { type: 'style', data: { size: 65 } };
  sendLocal(localStyle);
  edo.deliver([]);
  assert.equal(stopped, true);
  edo.deliver([caption, { type: 'unrelated' }]);
  sendLocal({ type: 'caption', data: { text: '本机字幕' } });
  assert.deepEqual(received, [[localStyle], [empty], [{ type: 'style' }, true], [caption, true]]);
});

test('OBS and ordinary browsers connect directly without an Edo bridge', () => {
  const receive = () => {};
  let connection;
  connectCaptionFeed(undefined, false, receive, callback => { connection = callback; });
  assert.equal(connection, receive);
});

test('unsupported APIs fall back only when the source is unmanaged', () => {
  const unknownVersion = { version: 2 };
  const rejectedTopic = { version: 1, subscribe() { throw new Error('Unsupported topic'); } };
  let fallbacks = 0;
  const local = () => { fallbacks++; };
  for (const edo of [unknownVersion, rejectedTopic]) {
    connectCaptionFeed(edo, true, () => {}, local);
    connectCaptionFeed(edo, false, () => {}, local);
  }
  assert.equal(fallbacks, 2);
});
