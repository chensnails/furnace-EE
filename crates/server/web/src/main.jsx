import React from 'react';
import { createRoot } from 'react-dom/client';
import { HashRouter } from 'react-router-dom';
import 'antd/dist/reset.css';
import './style.css';
import AppErrorBoundary from './app/AppErrorBoundary';
import App from './app/App';

createRoot(document.getElementById('root')).render(
  <AppErrorBoundary>
    <HashRouter>
      <App />
    </HashRouter>
  </AppErrorBoundary>,
);
