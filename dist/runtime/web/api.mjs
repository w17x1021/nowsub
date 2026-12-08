import { captionEndpoint } from './protocol.mjs';

const endpoint = captionEndpoint(location.search);
document.querySelector('#endpoint').textContent = endpoint;
const source = new URL('/', location.origin);
source.searchParams.set('api', endpoint);
source.searchParams.set('port', new URL(endpoint).port || '80');
document.querySelector('#source-link').href = source.href;
